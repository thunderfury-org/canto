use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use tracing::{info, warn};

use crate::config::{
    ConditionalFetchResult, FetchCondition, HttpValidators, RefreshStatus, SourceFetcher,
};
use crate::error::{CantoError, Result};
use crate::time::{now_rfc3339, now_unix_secs, parse_rfc3339_unix_secs};

pub const CN_IP_FILE: &str = "cn_ip.txt";
pub const CN_IP_META_FILE: &str = "cn_ip.meta.json";
pub const DEFAULT_CN_IP_URLS: &[&str] = &[
    "https://testingcf.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ip_list.txt",
    "https://fastly.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ip_list.txt",
    "https://raw.githubusercontent.com/juewuy/ShellCrash/master/bin/geodata/china_ip_list.txt",
];
pub const DEFAULT_CN_IP_URL: &str = DEFAULT_CN_IP_URLS[0];
pub const CN_IP_CANDIDATE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_CN_IP_BYTES: usize = 2 * 1024 * 1024;
const FNV1A_64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Clone, Copy)]
pub(crate) struct CnIpSpec {
    pub file_name: &'static str,
    pub meta_file_name: &'static str,
    pub field_name: &'static str,
    pub label: &'static str,
    pub default_urls: &'static [&'static str],
    pub parse_text: fn(&str) -> Result<Vec<String>>,
}

pub(crate) const CN_IPV4_SPEC: CnIpSpec = CnIpSpec {
    file_name: CN_IP_FILE,
    meta_file_name: CN_IP_META_FILE,
    field_name: "network.cn_ip_urls",
    label: "CN IP",
    default_urls: DEFAULT_CN_IP_URLS,
    parse_text: parse_cn_ip_text,
};

pub(crate) enum StagedCnIpRefresh {
    Done(CnIpRefreshReport),
    Ready(PendingCnIpCommit),
}

pub(crate) struct PendingCnIpCommit {
    spec: CnIpSpec,
    txt_path: PathBuf,
    meta_path: PathBuf,
    url: String,
    validators: HttpValidators,
    failures: Vec<String>,
    current_count: usize,
    cidrs: Vec<String>,
    next_hash: String,
}

impl PendingCnIpCommit {
    pub(crate) fn cidrs(&self) -> &[String] {
        &self.cidrs
    }

    pub(crate) fn fail_nft(self, err: &CantoError) -> CnIpRefreshReport {
        CnIpRefreshReport {
            status: RefreshStatus::Failed,
            message: with_fallback_summary(
                format!(
                    "Failed to apply {} list from {} to nftables: {err}; keeping current list and rules",
                    self.spec.label, self.url
                ),
                &self.failures,
            ),
            cidr_count: self.current_count,
            active_source_url: None,
            updated_nft: false,
            applied_cidrs: None,
        }
    }

    pub(crate) fn commit(self, applies_nft: bool) -> CnIpRefreshReport {
        let next_count = self.cidrs.len();
        let canonical = format_canonical_cn_ip(&self.cidrs);
        if let Err(err) = write_cn_ip_file(&self.txt_path, &canonical) {
            if !applies_nft {
                return CnIpRefreshReport {
                    status: RefreshStatus::Failed,
                    message: format!(
                        "Failed to write refreshed {} from {}: {err}; skipping metadata update",
                        self.spec.file_name, self.url
                    ),
                    cidr_count: self.current_count,
                    active_source_url: Some(self.url),
                    updated_nft: false,
                    applied_cidrs: None,
                };
            }
            warn!(
                "{} list from {} applied to nftables, but failed to persist {} (skipping metadata update): {err}",
                self.spec.label, self.url, self.spec.file_name
            );
            let message = with_fallback_summary(
                format!(
                    "{} list applied ({next_count} CIDRs) from {} (warning: failed to persist {}: {err})",
                    self.spec.label, self.url, self.spec.file_name
                ),
                &self.failures,
            );
            return CnIpRefreshReport {
                status: RefreshStatus::Applied,
                message,
                cidr_count: next_count,
                active_source_url: Some(self.url),
                updated_nft: true,
                applied_cidrs: Some(self.cidrs),
            };
        }

        let meta = CnIpMeta {
            source_url: self.url.clone(),
            validators: self.validators,
            updated_at: now_rfc3339(),
            cidr_count: next_count,
            content_hash: self.next_hash,
        };
        if let Err(err) = write_cn_ip_meta(&self.meta_path, &meta) {
            warn!("Failed to write {}: {err}", self.spec.meta_file_name);
        }

        info!(
            "Wrote {next_count} {} CIDRs to {}",
            self.spec.label,
            self.txt_path.display()
        );
        let message = with_fallback_summary(
            format!(
                "{} list applied ({next_count} CIDRs) from {}",
                self.spec.label, self.url
            ),
            &self.failures,
        );
        CnIpRefreshReport {
            status: RefreshStatus::Applied,
            message,
            cidr_count: next_count,
            active_source_url: Some(self.url),
            updated_nft: applies_nft,
            applied_cidrs: Some(self.cidrs),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CnIpMeta {
    pub source_url: String,
    #[serde(flatten)]
    pub validators: HttpValidators,
    pub updated_at: String,
    pub cidr_count: usize,
    pub content_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedCnIp {
    pub cidrs: Vec<String>,
    pub content_hash: String,
    pub active_source_url: Option<String>,
    pub updated_at_unix: Option<u64>,
    pub downloaded_on_startup: bool,
    pub startup_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CnIpRefreshReport {
    pub status: RefreshStatus,
    pub message: String,
    pub cidr_count: usize,
    pub active_source_url: Option<String>,
    pub updated_nft: bool,
    pub applied_cidrs: Option<Vec<String>>,
}

pub fn cn_ip_path(work_dir: &Path) -> PathBuf {
    work_dir.join(CN_IP_FILE)
}

pub fn cn_ip_meta_path(work_dir: &Path) -> PathBuf {
    work_dir.join(CN_IP_META_FILE)
}

pub fn read_cn_ip_meta(meta_path: &Path) -> Option<CnIpMeta> {
    let content = std::fs::read_to_string(meta_path).ok()?;
    serde_json::from_str(&content).ok()
}

pub fn write_cn_ip_meta(meta_path: &Path, meta: &CnIpMeta) -> Result<()> {
    let mut formatted = serde_json::to_string_pretty(meta)?;
    if !formatted.ends_with('\n') {
        formatted.push('\n');
    }
    atomic_write_file(meta_path, "json.next", formatted.as_bytes())
}

/// Returns the persisted `source_url` from `cn_ip.meta.json` only when its `content_hash`
/// matches the canonical `cidrs` list (guards against manual edits / `SIGHUP` drift).
pub fn matched_cn_ip_source_url(work_dir: &Path, cidrs: &[String]) -> Option<String> {
    matched_cn_ip_source_url_for_spec(&CN_IPV4_SPEC, work_dir, cidrs)
}

pub(crate) fn matched_cn_ip_source_url_for_spec(
    spec: &CnIpSpec,
    work_dir: &Path,
    cidrs: &[String],
) -> Option<String> {
    let content_hash = cn_ip_content_hash(cidrs);
    read_cn_ip_meta(&work_dir.join(spec.meta_file_name))
        .filter(|m| m.content_hash == content_hash)
        .map(|m| m.source_url)
}

pub fn validate_cn_ip_urls(urls: &[String]) -> Result<Vec<String>> {
    validate_cn_ip_urls_for_field(urls, "network.cn_ip_urls")
}

pub fn validate_cn_ip_urls_for_field(urls: &[String], field_name: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for raw in urls {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(CantoError::Config(format!(
                "{field_name} entry must not be empty"
            )));
        }
        if trimmed.chars().any(char::is_whitespace) {
            return Err(CantoError::Config(format!(
                "invalid URL in {field_name} (contains whitespace): '{trimmed}'"
            )));
        }
        let parsed = reqwest::Url::parse(trimmed).map_err(|e| {
            CantoError::Config(format!("invalid URL in {field_name} '{trimmed}': {e}"))
        })?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(CantoError::Config(format!(
                "{field_name} entry must use http:// or https:// with a host: '{trimmed}'"
            )));
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    Ok(out)
}

pub fn resolve_cn_ip_urls(configured: &[String]) -> Result<Vec<String>> {
    resolve_cn_ip_urls_for_spec(&CN_IPV4_SPEC, configured)
}

pub(crate) fn resolve_cn_ip_urls_for_spec(
    spec: &CnIpSpec,
    configured: &[String],
) -> Result<Vec<String>> {
    if configured.is_empty() {
        return Ok(spec.default_urls.iter().map(|u| (*u).to_string()).collect());
    }
    validate_cn_ip_urls_for_field(configured, spec.field_name)
}

pub fn format_canonical_cn_ip(cidrs: &[String]) -> String {
    if cidrs.is_empty() {
        return String::new();
    }
    let mut out = cidrs.join("\n");
    out.push('\n');
    out
}

/// Computes a deterministic 64-bit FNV-1a hex digest over the canonical CIDR list text.
pub fn cn_ip_content_hash(cidrs: &[String]) -> String {
    let canonical = format_canonical_cn_ip(cidrs);
    let mut hash = FNV1A_64_OFFSET_BASIS;
    for byte in canonical.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV1A_64_PRIME);
    }
    format!("{hash:016x}")
}

pub fn parse_cn_ip_text(text: &str) -> Result<Vec<String>> {
    let mut intervals: Vec<(u64, u64)> = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let token = trimmed.split_whitespace().next().unwrap_or(trimmed);
        match parse_ipv4_cidr_or_addr(token, idx + 1)? {
            Some((network, prefix)) => {
                let start = u64::from(network);
                let size = 1u64 << (32 - prefix);
                intervals.push((start, start + size - 1));
            }
            None => {
                warn!("Skipping invalid CN CIDR on line {}: {token}", idx + 1);
            }
        }
    }
    if intervals.is_empty() {
        return Err(CantoError::Config(
            "cn_ip.txt contains no valid IPv4 CIDRs".to_string(),
        ));
    }

    let merged = merge_intervals(intervals);
    if merged
        .iter()
        .any(|&(start, end)| start == 0 && end == u64::from(u32::MAX))
    {
        return Err(CantoError::Config(
            "cn_ip.txt covers the entire IPv4 space (0.0.0.0/0); refusing to bypass all traffic"
                .to_string(),
        ));
    }

    Ok(decompose_intervals(&merged))
}

/// Reads and normalizes `work_dir/cn_ip.txt`.
/// Returns `Ok(None)` only when the file does not exist; returns `Err` when unreadable,
/// oversized, or invalid so callers (`SIGHUP`, `status`, startup) can report the exact cause.
pub fn read_cn_ip_file(work_dir: &Path) -> Result<Option<Vec<String>>> {
    read_cn_ip_file_for_spec(&CN_IPV4_SPEC, work_dir)
}

pub(crate) fn read_cn_ip_file_for_spec(
    spec: &CnIpSpec,
    work_dir: &Path,
) -> Result<Option<Vec<String>>> {
    let path = work_dir.join(spec.file_name);
    if !path.exists() {
        return Ok(None);
    }
    let content = std::fs::read_to_string(&path)
        .map_err(|e| CantoError::Config(format!("Failed to read '{}': {e}", path.display())))?;
    if content.len() > MAX_CN_IP_BYTES {
        return Err(CantoError::Config(format!(
            "'{}' exceeds {MAX_CN_IP_BYTES} bytes",
            path.display()
        )));
    }
    (spec.parse_text)(&content).map(Some)
}

/// Loads `work_dir/cn_ip.txt` on startup without blocking on the network when valid.
/// If missing or unusable, downloads from `resolve_cn_ip_urls(configured_urls)`.
pub async fn load_cn_ip(
    work_dir: &Path,
    configured_urls: &[String],
    fetcher: &impl SourceFetcher,
) -> Result<LoadedCnIp> {
    load_cn_ip_for_spec(&CN_IPV4_SPEC, work_dir, configured_urls, fetcher).await
}

pub(crate) async fn load_cn_ip_for_spec(
    spec: &CnIpSpec,
    work_dir: &Path,
    configured_urls: &[String],
    fetcher: &impl SourceFetcher,
) -> Result<LoadedCnIp> {
    let _ = resolve_cn_ip_urls_for_spec(spec, configured_urls)?;
    let path = work_dir.join(spec.file_name);
    match read_cn_ip_file_for_spec(spec, work_dir) {
        Ok(Some(cidrs)) => {
            let content_hash = cn_ip_content_hash(&cidrs);
            let meta = read_cn_ip_meta(&work_dir.join(spec.meta_file_name));
            let matched_meta = meta.filter(|m| m.content_hash == content_hash);
            let active_source_url = matched_meta.as_ref().map(|m| m.source_url.clone());
            let updated_at_unix = matched_meta
                .as_ref()
                .and_then(|m| parse_rfc3339_unix_secs(&m.updated_at))
                .or_else(|| file_mtime_unix(&path));
            info!(
                "Using {} {} CIDRs from {}",
                cidrs.len(),
                spec.label,
                path.display()
            );
            return Ok(LoadedCnIp {
                cidrs,
                content_hash,
                active_source_url,
                updated_at_unix,
                downloaded_on_startup: false,
                startup_note: None,
            });
        }
        Ok(None) => {}
        Err(err) => {
            warn!("{} is unusable ({err}); redownloading", path.display());
        }
    }

    let report = refresh_cn_ip_inner(
        spec,
        work_dir,
        configured_urls,
        None,
        true,
        fetcher,
        CN_IP_CANDIDATE_TIMEOUT,
        false,
        |_| Ok(()),
    )
    .await;
    if report.status != RefreshStatus::Applied {
        return Err(CantoError::Config(report.message));
    }
    let cidrs = report.applied_cidrs.unwrap_or_default();
    let content_hash = cn_ip_content_hash(&cidrs);
    if report.message.contains("fallback after:") {
        warn!("{}", report.message);
    }
    Ok(LoadedCnIp {
        cidrs,
        content_hash,
        active_source_url: report.active_source_url,
        updated_at_unix: Some(now_unix_secs()),
        downloaded_on_startup: true,
        startup_note: Some(report.message),
    })
}

/// Offline update used by `canto config update-cn-ip [--force]`:
/// supports ordered multi-source failover, conditional requests, and zero-write skip when unchanged.
pub async fn update_cn_ip(
    work_dir: &Path,
    configured_urls: &[String],
    force: bool,
    fetcher: &impl SourceFetcher,
) -> Result<CnIpRefreshReport> {
    update_cn_ip_for_spec(&CN_IPV4_SPEC, work_dir, configured_urls, force, fetcher).await
}

pub(crate) async fn update_cn_ip_for_spec(
    spec: &CnIpSpec,
    work_dir: &Path,
    configured_urls: &[String],
    force: bool,
    fetcher: &impl SourceFetcher,
) -> Result<CnIpRefreshReport> {
    let _ = resolve_cn_ip_urls_for_spec(spec, configured_urls)?;
    let existing = match read_cn_ip_file_for_spec(spec, work_dir) {
        Ok(Some(cidrs)) => Some(cidrs),
        Ok(None) => None,
        Err(err) => {
            warn!(
                "{} is unusable ({err}); treating as missing for update",
                work_dir.join(spec.file_name).display()
            );
            None
        }
    };
    let report = refresh_cn_ip_inner(
        spec,
        work_dir,
        configured_urls,
        existing.as_deref(),
        force,
        fetcher,
        CN_IP_CANDIDATE_TIMEOUT,
        false,
        |_| Ok(()),
    )
    .await;
    if report.status == RefreshStatus::Failed {
        return Err(CantoError::Config(report.message));
    }
    Ok(report)
}

/// Online refresh orchestrator using `CN_IP_CANDIDATE_TIMEOUT` per candidate URL.
pub async fn refresh_cn_ip<F, H>(
    work_dir: &Path,
    configured_urls: &[String],
    current_cidrs: &[String],
    force: bool,
    fetcher: &F,
    on_before_commit: H,
) -> CnIpRefreshReport
where
    F: SourceFetcher,
    H: FnOnce(&[String]) -> Result<()>,
{
    refresh_cn_ip_with_timeout(
        work_dir,
        configured_urls,
        current_cidrs,
        force,
        fetcher,
        CN_IP_CANDIDATE_TIMEOUT,
        on_before_commit,
    )
    .await
}

/// Online refresh orchestrator with explicit per-candidate timeout.
pub async fn refresh_cn_ip_with_timeout<F, H>(
    work_dir: &Path,
    configured_urls: &[String],
    current_cidrs: &[String],
    force: bool,
    fetcher: &F,
    candidate_timeout: Duration,
    on_before_commit: H,
) -> CnIpRefreshReport
where
    F: SourceFetcher,
    H: FnOnce(&[String]) -> Result<()>,
{
    refresh_cn_ip_for_spec(
        &CN_IPV4_SPEC,
        work_dir,
        configured_urls,
        current_cidrs,
        force,
        fetcher,
        candidate_timeout,
        on_before_commit,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn refresh_cn_ip_for_spec<F, H>(
    spec: &CnIpSpec,
    work_dir: &Path,
    configured_urls: &[String],
    current_cidrs: &[String],
    force: bool,
    fetcher: &F,
    candidate_timeout: Duration,
    on_before_commit: H,
) -> CnIpRefreshReport
where
    F: SourceFetcher,
    H: FnOnce(&[String]) -> Result<()>,
{
    refresh_cn_ip_inner(
        spec,
        work_dir,
        configured_urls,
        Some(current_cidrs),
        force,
        fetcher,
        candidate_timeout,
        true,
        on_before_commit,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn refresh_cn_ip_inner<F, H>(
    spec: &CnIpSpec,
    work_dir: &Path,
    configured_urls: &[String],
    current_cidrs: Option<&[String]>,
    force: bool,
    fetcher: &F,
    candidate_timeout: Duration,
    applies_nft: bool,
    on_before_commit: H,
) -> CnIpRefreshReport
where
    F: SourceFetcher,
    H: FnOnce(&[String]) -> Result<()>,
{
    match stage_cn_ip_refresh(
        spec,
        work_dir,
        configured_urls,
        current_cidrs,
        force,
        fetcher,
        candidate_timeout,
    )
    .await
    {
        StagedCnIpRefresh::Done(report) => report,
        StagedCnIpRefresh::Ready(pending) => {
            if let Err(err) = on_before_commit(pending.cidrs()) {
                return pending.fail_nft(&err);
            }
            pending.commit(applies_nft)
        }
    }
}

pub(crate) async fn stage_cn_ip_refresh<F: SourceFetcher>(
    spec: &CnIpSpec,
    work_dir: &Path,
    configured_urls: &[String],
    current_cidrs: Option<&[String]>,
    force: bool,
    fetcher: &F,
    candidate_timeout: Duration,
) -> StagedCnIpRefresh {
    let urls = match resolve_cn_ip_urls_for_spec(spec, configured_urls) {
        Ok(urls) => urls,
        Err(err) => {
            return StagedCnIpRefresh::Done(CnIpRefreshReport {
                status: RefreshStatus::Failed,
                message: err.to_string(),
                cidr_count: current_cidrs.map(<[String]>::len).unwrap_or(0),
                active_source_url: None,
                updated_nft: false,
                applied_cidrs: None,
            });
        }
    };

    let txt_path = work_dir.join(spec.file_name);
    let meta_path = work_dir.join(spec.meta_file_name);
    let existing_meta = read_cn_ip_meta(&meta_path);
    let current_hash = current_cidrs.map(cn_ip_content_hash);
    let current_count = current_cidrs.map(<[String]>::len).unwrap_or(0);
    let mut failures: Vec<String> = Vec::new();

    for url in &urls {
        let condition =
            build_cn_ip_condition(url, force, current_hash.as_deref(), existing_meta.as_ref());
        info!("Fetching {} list from {url}", spec.label);
        let fetched = match tokio::time::timeout(
            candidate_timeout,
            fetcher.fetch_conditional(url, &condition),
        )
        .await
        {
            Ok(Ok(result)) => result,
            Ok(Err(err)) => {
                record_candidate_failure(&mut failures, url, err);
                continue;
            }
            Err(_) => {
                record_candidate_failure(
                    &mut failures,
                    url,
                    format!("timed out after {candidate_timeout:?}"),
                );
                continue;
            }
        };

        match fetched {
            ConditionalFetchResult::NotModified(validators) => {
                if force || current_cidrs.is_none() {
                    let detail = if force {
                        "unexpected HTTP 304 Not Modified on forced request".to_string()
                    } else {
                        format!(
                            "unexpected HTTP 304 Not Modified without a valid local {}",
                            spec.file_name
                        )
                    };
                    record_candidate_failure(&mut failures, url, detail);
                    continue;
                }
                if let (Some(cur_hash), Some(meta)) =
                    (current_hash.as_deref(), existing_meta.as_ref())
                    && meta.source_url == *url
                    && meta.content_hash == cur_hash
                    && meta.validators != validators
                {
                    let next_meta = CnIpMeta {
                        validators,
                        ..meta.clone()
                    };
                    if let Err(e) = write_cn_ip_meta(&meta_path, &next_meta) {
                        warn!("Failed to update {} on 304: {e}", spec.meta_file_name);
                    }
                }
                let message = with_fallback_summary(
                    format!("{} list not modified (HTTP 304) from {url}", spec.label),
                    &failures,
                );
                return StagedCnIpRefresh::Done(CnIpRefreshReport {
                    status: RefreshStatus::NotModified,
                    message,
                    cidr_count: current_count,
                    active_source_url: Some(url.clone()),
                    updated_nft: false,
                    applied_cidrs: None,
                });
            }
            ConditionalFetchResult::Modified { body, validators } => {
                if body.len() > MAX_CN_IP_BYTES {
                    record_candidate_failure(
                        &mut failures,
                        url,
                        format!("response exceeds {MAX_CN_IP_BYTES} bytes"),
                    );
                    continue;
                }
                let cidrs = match (spec.parse_text)(&body) {
                    Ok(cidrs) => cidrs,
                    Err(err) => {
                        record_candidate_failure(&mut failures, url, err);
                        continue;
                    }
                };
                let next_hash = cn_ip_content_hash(&cidrs);
                let next_count = cidrs.len();

                if current_cidrs == Some(cidrs.as_slice()) {
                    sync_cn_ip_meta_on_unchanged(
                        spec,
                        work_dir,
                        &meta_path,
                        url,
                        &validators,
                        next_count,
                        &next_hash,
                        existing_meta.as_ref(),
                    );
                    let message = with_fallback_summary(
                        format!(
                            "{} list unchanged ({next_count} CIDRs) from {url}",
                            spec.label
                        ),
                        &failures,
                    );
                    return StagedCnIpRefresh::Done(CnIpRefreshReport {
                        status: RefreshStatus::Unchanged,
                        message,
                        cidr_count: next_count,
                        active_source_url: Some(url.clone()),
                        updated_nft: false,
                        applied_cidrs: None,
                    });
                }

                return StagedCnIpRefresh::Ready(PendingCnIpCommit {
                    spec: *spec,
                    txt_path,
                    meta_path,
                    url: url.clone(),
                    validators,
                    failures,
                    current_count,
                    cidrs,
                    next_hash,
                });
            }
        }
    }

    StagedCnIpRefresh::Done(CnIpRefreshReport {
        status: RefreshStatus::Failed,
        message: format!(
            "Failed to download {} from all configured sources: {}",
            spec.file_name,
            failures.join("; ")
        ),
        cidr_count: current_count,
        active_source_url: None,
        updated_nft: false,
        applied_cidrs: None,
    })
}

fn build_cn_ip_condition(
    url: &str,
    force: bool,
    current_hash: Option<&str>,
    meta: Option<&CnIpMeta>,
) -> FetchCondition {
    if force {
        return FetchCondition::default();
    }
    let (Some(cur_hash), Some(meta)) = (current_hash, meta) else {
        return FetchCondition::default();
    };
    if meta.source_url == url && meta.content_hash == cur_hash {
        meta.validators.clone()
    } else {
        FetchCondition::default()
    }
}

fn record_candidate_failure(failures: &mut Vec<String>, url: &str, detail: impl std::fmt::Display) {
    let reason = format!("{url}: {detail}");
    warn!("CN IP candidate failed, trying next if available: {reason}");
    failures.push(reason);
}

#[allow(clippy::too_many_arguments)]
fn sync_cn_ip_meta_on_unchanged(
    spec: &CnIpSpec,
    work_dir: &Path,
    meta_path: &Path,
    url: &str,
    validators: &HttpValidators,
    cidr_count: usize,
    content_hash: &str,
    existing: Option<&CnIpMeta>,
) {
    let matches_all = existing.is_some_and(|m| {
        m.source_url == url
            && m.validators == *validators
            && m.cidr_count == cidr_count
            && m.content_hash == content_hash
    });
    if matches_all {
        return;
    }
    // Avoid writing metadata pointing at an unpersisted in-memory list when a prior write failed.
    if existing.is_none_or(|m| m.content_hash != content_hash) {
        let disk_matches = read_cn_ip_file_for_spec(spec, work_dir)
            .ok()
            .flatten()
            .is_some_and(|disk_cidrs| cn_ip_content_hash(&disk_cidrs) == content_hash);
        if !disk_matches {
            warn!(
                "Skipping {} sync on unchanged refresh because on-disk {} differs from active list",
                spec.meta_file_name, spec.file_name
            );
            return;
        }
    }
    let updated_at = existing
        .filter(|m| m.content_hash == content_hash)
        .map(|m| m.updated_at.clone())
        .unwrap_or_else(now_rfc3339);
    let next_meta = CnIpMeta {
        source_url: url.to_string(),
        validators: validators.clone(),
        updated_at,
        cidr_count,
        content_hash: content_hash.to_string(),
    };
    if let Err(err) = write_cn_ip_meta(meta_path, &next_meta) {
        warn!(
            "Failed to sync {} on unchanged refresh: {err}",
            spec.meta_file_name
        );
    }
}

fn with_fallback_summary(base: String, failures: &[String]) -> String {
    if failures.is_empty() {
        base
    } else {
        format!("{base} (fallback after: {})", failures.join("; "))
    }
}

fn file_mtime_unix(path: &Path) -> Option<u64> {
    std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

pub fn write_cn_ip_file(path: &Path, body: &str) -> Result<()> {
    atomic_write_file(path, "txt.next", body.as_bytes())
}

fn atomic_write_file(path: &Path, next_ext: &str, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let next = path.with_extension(next_ext);
    std::fs::write(&next, bytes)
        .map_err(|e| CantoError::Config(format!("Failed to write '{}': {e}", next.display())))?;
    if let Err(e) = std::fs::rename(&next, path) {
        let _ = std::fs::remove_file(&next);
        return Err(CantoError::Config(format!(
            "Failed to atomically install '{}': {e}",
            path.display()
        )));
    }
    Ok(())
}

fn parse_ipv4_cidr_or_addr(token: &str, line_no: usize) -> Result<Option<(u32, u8)>> {
    if token.contains(':') {
        return Ok(None);
    }
    let (ip_str, prefix) = match token.split_once('/') {
        Some((ip, prefix_str)) => {
            if !prefix_str.bytes().all(|b| b.is_ascii_digit()) || prefix_str.is_empty() {
                return Ok(None);
            }
            if prefix_str.len() > 1 && prefix_str.starts_with('0') {
                return Ok(None);
            }
            let Ok(prefix) = prefix_str.parse::<u8>() else {
                return Ok(None);
            };
            if prefix > 32 {
                return Ok(None);
            }
            (ip, prefix)
        }
        None => (token, 32),
    };

    let Some(ip) = parse_strict_ipv4_u32(ip_str) else {
        return Ok(None);
    };

    if prefix == 0 {
        return Err(CantoError::Config(format!(
            "cn_ip.txt line {line_no} contains forbidden /0 CIDR '{token}'; refusing to bypass all IPv4 traffic"
        )));
    }

    let mask = if prefix == 32 {
        u32::MAX
    } else {
        !0u32 << (32 - prefix)
    };
    let network = ip & mask;
    if network != ip {
        warn!(
            "Normalized non-canonical CN CIDR on line {line_no}: {token} -> {}/{prefix}",
            Ipv4Addr::from(network)
        );
    }
    Ok(Some((network, prefix)))
}

fn parse_strict_ipv4_u32(value: &str) -> Option<u32> {
    let mut parts = value.split('.');
    let mut octets = [0u8; 4];
    for octet in &mut octets {
        let raw = parts.next()?;
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if raw.len() > 1 && raw.starts_with('0') {
            return None;
        }
        *octet = raw.parse::<u8>().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(u32::from(Ipv4Addr::from(octets)))
}

fn merge_intervals(mut intervals: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    intervals.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(intervals.len());
    for (start, end) in intervals {
        if let Some(last) = merged.last_mut()
            && start <= last.1.saturating_add(1)
        {
            if end > last.1 {
                last.1 = end;
            }
            continue;
        }
        merged.push((start, end));
    }
    merged
}

fn decompose_intervals(merged: &[(u64, u64)]) -> Vec<String> {
    let mut out = Vec::new();
    for &(start, end) in merged {
        let mut cursor = start;
        while cursor <= end {
            let align_shift = if cursor == 0 {
                31
            } else {
                cursor.trailing_zeros().min(31)
            };
            let remaining = end - cursor + 1;
            let max_block_shift = 63 - remaining.leading_zeros();
            let shift = align_shift.min(max_block_shift);
            let prefix = 32 - shift as u8;
            out.push(format!("{}/{prefix}", Ipv4Addr::from(cursor as u32)));
            cursor += 1u64 << shift;
        }
    }
    out
}

#[cfg(test)]
#[path = "cnip_tests.rs"]
mod tests;
