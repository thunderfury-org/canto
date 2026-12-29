use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

use crate::config::gateway::GatewayConfig;
use crate::config::overlay::{
    OverlayOptions, RuntimeNetworkHints, apply_runtime_overlay, extract_runtime_network_hints,
    load_source, write_runtime_config,
};
use crate::config::settings::NetworkSettings;
use crate::config::source::{
    ConditionalFetchResult, FetchCondition, HttpFetcher, HttpValidators, InitialConfigReport,
    RefreshOutcome, RefreshReport, RefreshStatus, SourceCacheMeta, SourceFetcher, SourceLocator,
    StartupLoadSource, parse_source_object, read_source_cache, read_source_cache_meta,
    source_cache_meta_path, source_cache_path, write_source_cache, write_source_cache_meta,
};
use crate::config::validator::{ConfigValidator, SingBoxValidator};
use crate::error::{CantoError, Result};
use crate::time::now_rfc3339;

pub struct StagedCandidateConfig {
    pub raw: Value,
    pub overlayed: Value,
    pub hints: RuntimeNetworkHints,
    pub validators: Option<HttpValidators>,
}

struct StagingFileGuard {
    path: PathBuf,
    active: bool,
}

impl StagingFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for StagingFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Deep module managing gateway source ingestion, conditional HTTP fetching,
/// overlay injection, syntax validation, last-good caching, and atomic runtime updates.
pub struct RuntimeConfigEngine<F = HttpFetcher, V = SingBoxValidator> {
    locator: SourceLocator,
    network: NetworkSettings,
    overlay_options: OverlayOptions,
    work_dir: PathBuf,
    runtime_path: PathBuf,
    cache_path: PathBuf,
    meta_path: PathBuf,
    fetcher: F,
    validator: V,
}

impl RuntimeConfigEngine<HttpFetcher, SingBoxValidator> {
    /// Constructs a production engine directly from managed `GatewayConfig` using default
    /// `HttpFetcher` and `SingBoxValidator`.
    pub fn from_gateway_config(work_dir: &Path, gateway: &GatewayConfig) -> Result<Self> {
        let locator = SourceLocator::parse(&gateway.singbox.source)?;
        let work_dir = work_dir.to_path_buf();
        let runtime_path = gateway.singbox.config_path.clone();
        let cache_path = source_cache_path(&work_dir);
        let meta_path = source_cache_meta_path(&work_dir);
        let fetcher = HttpFetcher::default();
        let binary_paths = crate::singbox::resolve_binary_paths(&gateway.singbox.binary, &work_dir);
        let validator = SingBoxValidator::from_paths(binary_paths);
        Ok(Self {
            locator,
            network: gateway.network.clone(),
            overlay_options: OverlayOptions::from_singbox(&gateway.singbox),
            work_dir,
            runtime_path,
            cache_path,
            meta_path,
            fetcher,
            validator,
        })
    }
}

impl<F, V> RuntimeConfigEngine<F, V>
where
    F: SourceFetcher,
    V: ConfigValidator,
{
    /// Constructs an engine with explicit dependencies (useful for tests with mock fetcher/validator).
    pub fn new(
        locator: SourceLocator,
        network: NetworkSettings,
        work_dir: PathBuf,
        runtime_path: PathBuf,
        fetcher: F,
        validator: V,
    ) -> Self {
        let cache_path = source_cache_path(&work_dir);
        let meta_path = source_cache_meta_path(&work_dir);
        Self {
            locator,
            network,
            overlay_options: OverlayOptions::default(),
            work_dir,
            runtime_path,
            cache_path,
            meta_path,
            fetcher,
            validator,
        }
    }

    pub fn with_overlay_options(mut self, options: OverlayOptions) -> Self {
        self.overlay_options = options;
        self
    }

    pub fn network(&self) -> &NetworkSettings {
        &self.network
    }

    pub fn overlay_options(&self) -> &OverlayOptions {
        &self.overlay_options
    }

    /// Fetches (or loads), overlays, and validates a candidate config in a temporary
    /// staging file without modifying `runtime_path`, `source-cache.json`, or
    /// `source-cache.meta.json`.
    pub async fn stage_candidate(&self) -> Result<StagedCandidateConfig> {
        let (raw, validators) = match &self.locator {
            SourceLocator::File(path) => (load_source(path)?, None),
            SourceLocator::Url(url) => match self
                .fetcher
                .fetch_conditional(url, &FetchCondition::default())
                .await?
            {
                ConditionalFetchResult::Modified { body, validators } => {
                    (parse_source_object(&body, url)?, Some(validators))
                }
                ConditionalFetchResult::NotModified(_) => {
                    return Err(CantoError::Config(format!(
                        "Source '{url}' unexpectedly returned HTTP 304 without conditional headers"
                    )));
                }
            },
        };
        let overlayed = apply_runtime_overlay(raw.clone(), &self.network, &self.overlay_options)?;
        let parent = self
            .runtime_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(&self.work_dir);
        fs::create_dir_all(parent)?;
        let staging_path = parent.join(format!(
            ".config.stage.{}.{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let staging_guard = StagingFileGuard::new(staging_path.clone());
        write_runtime_config(&overlayed, &staging_path)
            .map_err(|e| CantoError::Config(format!("Failed to write staging config: {e}")))?;
        self.validator
            .validate_config(&staging_path)
            .map_err(|e| CantoError::Config(format!("Candidate config failed validation: {e}")))?;
        drop(staging_guard);
        let hints = extract_runtime_network_hints(&overlayed);
        Ok(StagedCandidateConfig {
            raw,
            overlayed,
            hints,
            validators,
        })
    }

    pub fn commit_candidate_cache(&self, candidate: &StagedCandidateConfig) {
        if let SourceLocator::Url(url) = &self.locator
            && let Some(ref validators) = candidate.validators
        {
            self.persist_cache_and_meta(url, &candidate.raw, validators);
        }
    }

    pub fn locator(&self) -> &SourceLocator {
        &self.locator
    }

    pub fn is_url_source(&self) -> bool {
        self.locator.is_url()
    }

    pub fn runtime_path(&self) -> &Path {
        &self.runtime_path
    }

    pub fn cache_path(&self) -> &Path {
        &self.cache_path
    }

    pub fn meta_path(&self) -> &Path {
        &self.meta_path
    }

    /// Obtains raw source config from file or URL (falling back to cache on failure).
    pub async fn obtain_raw_source(&self) -> Result<Value> {
        match &self.locator {
            SourceLocator::Url(url) => {
                let live = match self.fetcher.fetch(url).await {
                    Ok(body) => parse_source_object(&body, url),
                    Err(err) => Err(err),
                };
                match live {
                    Ok(value) => Ok(value),
                    Err(err) => read_source_cache(&self.cache_path).ok_or(err),
                }
            }
            SourceLocator::File(path) => load_source(path),
        }
    }

    /// Prepares initial runtime config, returning only the overlayed JSON.
    pub async fn prepare_initial(&self) -> Result<Value> {
        Ok(self.prepare_initial_detailed().await?.overlayed)
    }

    /// Prepares initial runtime config with full startup provenance:
    /// uses conditional HTTP requests when valid cache metadata matches the current URL,
    /// always re-applies gateway overlays and validates before atomic install, and records
    /// `StartupLoadSource::CacheFallback` when falling back to `source-cache.json`.
    pub async fn prepare_initial_detailed(&self) -> Result<InitialConfigReport> {
        if let Some(parent) = self.runtime_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir_all(&self.work_dir)?;
        info!("Loading source config from {}", self.locator);

        match &self.locator {
            SourceLocator::File(path) => {
                let raw = load_source(path)?;
                let overlayed = apply_runtime_overlay(raw, &self.network, &self.overlay_options)?;
                self.stage_validate_and_install_with(&overlayed, |_| Ok(()))?;
                info!(
                    "Runtime configuration successfully initialized at {}",
                    self.runtime_path.display()
                );
                Ok(InitialConfigReport {
                    overlayed,
                    load_source: StartupLoadSource::File,
                    fallback_error: None,
                })
            }
            SourceLocator::Url(url) => self.prepare_initial_url(url).await,
        }
    }

    async fn prepare_initial_url(&self, url: &str) -> Result<InitialConfigReport> {
        let cached = read_source_cache(&self.cache_path);
        let existing_meta = read_source_cache_meta(&self.meta_path);
        let condition = build_condition(url, cached.is_some(), existing_meta.as_ref());

        match self.fetcher.fetch_conditional(url, &condition).await {
            Ok(ConditionalFetchResult::NotModified(validators)) => {
                let Some(raw) = cached else {
                    return Err(CantoError::Config(format!(
                        "Source '{url}' returned HTTP 304 Not Modified without a usable local cache"
                    )));
                };
                let overlayed = apply_runtime_overlay(raw, &self.network, &self.overlay_options)?;
                self.stage_validate_and_install_with(&overlayed, |_| Ok(()))?;
                self.update_meta_if_changed(url, existing_meta.as_ref(), &validators, false);
                info!(
                    "Source '{}' returned 304 Not Modified; re-applied overlay from local cache",
                    url
                );
                Ok(InitialConfigReport {
                    overlayed,
                    load_source: StartupLoadSource::Live,
                    fallback_error: None,
                })
            }
            Ok(ConditionalFetchResult::Modified { body, validators }) => {
                match parse_source_object(&body, url) {
                    Ok(raw) => {
                        let overlayed = apply_runtime_overlay(
                            raw.clone(),
                            &self.network,
                            &self.overlay_options,
                        )?;
                        self.stage_validate_and_install_with(&overlayed, |_| Ok(()))?;
                        self.persist_cache_and_meta(url, &raw, &validators);
                        info!(
                            "Runtime configuration successfully initialized at {}",
                            self.runtime_path.display()
                        );
                        Ok(InitialConfigReport {
                            overlayed,
                            load_source: StartupLoadSource::Live,
                            fallback_error: None,
                        })
                    }
                    Err(err) => self.fallback_initial_from_cache(url, cached, err),
                }
            }
            Err(err) => self.fallback_initial_from_cache(url, cached, err),
        }
    }

    fn fallback_initial_from_cache(
        &self,
        url: &str,
        cached: Option<Value>,
        err: CantoError,
    ) -> Result<InitialConfigReport> {
        let Some(raw) = cached else {
            return Err(err);
        };
        let reason = err.to_string();
        warn!("Failed to fetch live source '{url}' ({reason}); falling back to last-good cache");
        let overlayed = apply_runtime_overlay(raw, &self.network, &self.overlay_options)?;
        self.stage_validate_and_install_with(&overlayed, |_| Ok(()))?;
        info!(
            "Runtime configuration initialized from cache fallback at {}",
            self.runtime_path.display()
        );
        Ok(InitialConfigReport {
            overlayed,
            load_source: StartupLoadSource::CacheFallback,
            fallback_error: Some(reason),
        })
    }

    fn stage_validate_and_install_with<H>(
        &self,
        overlayed: &Value,
        on_before_commit: H,
    ) -> Result<()>
    where
        H: FnOnce(RuntimeNetworkHints) -> Result<()>,
    {
        let next = self.runtime_path.with_extension("json.next");
        let mut staging_guard = StagingFileGuard::new(next.clone());
        write_runtime_config(overlayed, &next)
            .map_err(|e| CantoError::Config(format!("Failed to write staging config: {e}")))?;

        self.validator
            .validate_config(&next)
            .map_err(|e| CantoError::Config(format!("Refreshed config failed validation: {e}")))?;

        let next_hints = extract_runtime_network_hints(overlayed);
        on_before_commit(next_hints)
            .map_err(|e| CantoError::Network(format!("Pre-commit network refresh failed: {e}")))?;

        fs::rename(&next, &self.runtime_path).map_err(|e| {
            CantoError::Io(std::io::Error::new(
                e.kind(),
                format!("Failed to install refreshed runtime config: {e}"),
            ))
        })?;
        staging_guard.disarm();
        Ok(())
    }

    /// Refreshes source at runtime using conditional requests.
    pub async fn refresh(&self) -> Result<RefreshOutcome> {
        self.refresh_with(|_| Ok(())).await
    }

    /// Refreshes source at runtime, invoking `on_before_commit` after staging and validation
    /// but BEFORE atomically replacing `runtime_path` or updating `source-cache.json`.
    pub async fn refresh_with<H>(&self, on_before_commit: H) -> Result<RefreshOutcome>
    where
        H: FnOnce(RuntimeNetworkHints) -> Result<()>,
    {
        let (report, applied_raw) = self.refresh_inner(false, on_before_commit).await;
        match (report.status, applied_raw, report.applied_overlay) {
            (RefreshStatus::Applied, Some(raw), Some(overlayed)) => {
                Ok(RefreshOutcome::Apply { raw, overlayed })
            }
            _ => Ok(RefreshOutcome::KeepCurrent),
        }
    }

    /// Refreshes source (both URL and local file) and returns a detailed outcome report.
    ///
    /// When `force` is `true`, skips HTTP `If-None-Match` / `If-Modified-Since` headers,
    /// while still comparing the overlayed JSON to avoid unnecessary restarts.
    pub async fn refresh_detailed<H>(&self, force: bool, on_before_commit: H) -> RefreshReport
    where
        H: FnOnce(RuntimeNetworkHints) -> Result<()>,
    {
        self.refresh_inner(force, on_before_commit).await.0
    }

    async fn refresh_inner<H>(
        &self,
        force: bool,
        on_before_commit: H,
    ) -> (RefreshReport, Option<Value>)
    where
        H: FnOnce(RuntimeNetworkHints) -> Result<()>,
    {
        let result = match &self.locator {
            SourceLocator::Url(url) => self.refresh_url_inner(url, force, on_before_commit).await,
            SourceLocator::File(path) => self.refresh_file_inner(path, on_before_commit),
        };
        match result {
            Ok(outcome) => outcome,
            Err(err) => {
                let message = err.to_string();
                warn!("{message}; keeping current config");
                info!("Source refresh kept the current configuration");
                (
                    RefreshReport {
                        status: RefreshStatus::Failed,
                        message,
                        applied_overlay: None,
                    },
                    None,
                )
            }
        }
    }

    async fn refresh_url_inner<H>(
        &self,
        url: &str,
        force: bool,
        on_before_commit: H,
    ) -> Result<(RefreshReport, Option<Value>)>
    where
        H: FnOnce(RuntimeNetworkHints) -> Result<()>,
    {
        let cached = read_source_cache(&self.cache_path);
        let existing_meta = read_source_cache_meta(&self.meta_path);
        let condition = if force {
            FetchCondition::default()
        } else {
            build_condition(url, cached.is_some(), existing_meta.as_ref())
        };

        let (body, validators) = match self
            .fetcher
            .fetch_conditional(url, &condition)
            .await
            .map_err(|e| CantoError::Config(format!("Source refresh fetch failed: {e}")))?
        {
            ConditionalFetchResult::NotModified(validators) => {
                self.update_meta_if_changed(url, existing_meta.as_ref(), &validators, false);
                info!("Source refresh received HTTP 304 Not Modified");
                info!("Source refresh kept the current configuration");
                return Ok((
                    RefreshReport {
                        status: RefreshStatus::NotModified,
                        message: "Source not modified (HTTP 304)".to_string(),
                        applied_overlay: None,
                    },
                    None,
                ));
            }
            ConditionalFetchResult::Modified { body, validators } => (body, validators),
        };

        let raw = parse_source_object(&body, url)
            .map_err(|e| CantoError::Config(format!("Source refresh JSON parse failed: {e}")))?;

        let (report, applied_raw) = self.apply_candidate_raw(&raw, on_before_commit)?;
        match report.status {
            RefreshStatus::Applied => {
                self.persist_cache_and_meta(url, &raw, &validators);
            }
            RefreshStatus::Unchanged => {
                self.sync_cache_and_meta_on_unchanged(
                    url,
                    &raw,
                    cached.as_ref(),
                    existing_meta.as_ref(),
                    &validators,
                );
            }
            RefreshStatus::NotModified | RefreshStatus::Failed => {}
        }
        Ok((report, applied_raw))
    }

    fn refresh_file_inner<H>(
        &self,
        path: &Path,
        on_before_commit: H,
    ) -> Result<(RefreshReport, Option<Value>)>
    where
        H: FnOnce(RuntimeNetworkHints) -> Result<()>,
    {
        let raw = load_source(path)
            .map_err(|e| CantoError::Config(format!("Source refresh file read failed: {e}")))?;
        self.apply_candidate_raw(&raw, on_before_commit)
    }

    fn apply_candidate_raw<H>(
        &self,
        raw: &Value,
        on_before_commit: H,
    ) -> Result<(RefreshReport, Option<Value>)>
    where
        H: FnOnce(RuntimeNetworkHints) -> Result<()>,
    {
        let overlayed = apply_runtime_overlay(raw.clone(), &self.network, &self.overlay_options)
            .map_err(|e| CantoError::Config(format!("Source refresh overlay failed: {e}")))?;

        if let Some(current) = self.read_current_runtime_json()
            && current == overlayed
        {
            info!("Source refresh kept the current configuration");
            return Ok((
                RefreshReport {
                    status: RefreshStatus::Unchanged,
                    message: "Overlayed configuration unchanged".to_string(),
                    applied_overlay: None,
                },
                None,
            ));
        }

        self.stage_validate_and_install_with(&overlayed, on_before_commit)?;
        info!("Refreshed runtime configuration successfully applied");
        Ok((
            RefreshReport {
                status: RefreshStatus::Applied,
                message: "Refreshed runtime configuration applied".to_string(),
                applied_overlay: Some(overlayed),
            },
            Some(raw.clone()),
        ))
    }

    /// Writes `source-cache.json` first and only updates `source-cache.meta.json` if the
    /// cache write succeeds, preventing a new ETag from ever pointing at stale cached content.
    fn persist_cache_and_meta(&self, url: &str, raw: &Value, validators: &HttpValidators) {
        if let Err(e) = write_source_cache(&self.cache_path, raw) {
            warn!(
                "Failed to write source cache (skipping metadata update to keep cache/meta aligned): {e}"
            );
            return;
        }
        let now = now_rfc3339();
        let meta = SourceCacheMeta {
            source_url: url.to_string(),
            validators: validators.clone(),
            cached_at: now.clone(),
            last_applied_at: now,
        };
        if let Err(e) = write_source_cache_meta(&self.meta_path, &meta) {
            warn!("Failed to write source cache metadata: {e}");
        }
    }

    /// Keeps `source-cache.json` and `source-cache.meta.json` consistent on `Unchanged` refreshes
    /// (for example when only overlaid fields changed or the cache file was deleted).
    /// Performs zero disk writes when both cache content and validators already match.
    fn sync_cache_and_meta_on_unchanged(
        &self,
        url: &str,
        raw: &Value,
        cached: Option<&Value>,
        existing: Option<&SourceCacheMeta>,
        validators: &HttpValidators,
    ) {
        let cache_matches = cached == Some(raw);
        let same_url = existing.is_some_and(|meta| meta.source_url == url);
        let meta_matches = existing.is_some_and(|meta| same_url && meta.validators == *validators);

        if cache_matches && meta_matches {
            return;
        }

        if !cache_matches {
            if let Err(e) = write_source_cache(&self.cache_path, raw) {
                warn!(
                    "Failed to refresh source cache on unchanged overlay (skipping metadata update): {e}"
                );
                return;
            }
            let now = now_rfc3339();
            let last_applied_at = existing
                .filter(|_| same_url)
                .map(|meta| meta.last_applied_at.clone())
                .unwrap_or_else(|| now.clone());
            let next_meta = SourceCacheMeta {
                source_url: url.to_string(),
                validators: validators.clone(),
                cached_at: now,
                last_applied_at,
            };
            if let Err(e) = write_source_cache_meta(&self.meta_path, &next_meta) {
                warn!("Failed to write source cache metadata: {e}");
            }
            return;
        }

        self.update_meta_if_changed(url, existing, validators, true);
    }

    fn update_meta_if_changed(
        &self,
        url: &str,
        existing: Option<&SourceCacheMeta>,
        validators: &HttpValidators,
        allow_url_switch: bool,
    ) {
        let same_url = existing.is_some_and(|meta| meta.source_url == url);
        if !same_url && !allow_url_switch && existing.is_some() {
            return;
        }
        if let Some(meta) = existing
            && same_url
            && meta.validators == *validators
        {
            return;
        }
        let now = now_rfc3339();
        let (cached_at, last_applied_at) = match existing.filter(|_| same_url) {
            Some(meta) => (meta.cached_at.clone(), meta.last_applied_at.clone()),
            None => (now.clone(), now),
        };
        let next_meta = SourceCacheMeta {
            source_url: url.to_string(),
            validators: validators.clone(),
            cached_at,
            last_applied_at,
        };
        if let Err(e) = write_source_cache_meta(&self.meta_path, &next_meta) {
            warn!("Failed to write source cache metadata: {e}");
        }
    }

    /// Exports overlay config to a custom output path (used by `canto config generate`).
    pub async fn export_overlay(&self, output: Option<&Path>) -> Result<PathBuf> {
        let out_path = output.unwrap_or(&self.runtime_path);
        let raw = self.obtain_raw_source().await?;
        let overlayed = apply_runtime_overlay(raw, &self.network, &self.overlay_options)?;
        write_runtime_config(&overlayed, out_path)?;
        Ok(out_path.to_path_buf())
    }

    pub fn read_current_runtime_json(&self) -> Option<Value> {
        let text = fs::read_to_string(&self.runtime_path).ok()?;
        serde_json::from_str(&text).ok().filter(Value::is_object)
    }
}

fn build_condition(
    url: &str,
    has_valid_cache: bool,
    meta: Option<&SourceCacheMeta>,
) -> FetchCondition {
    if !has_valid_cache {
        return FetchCondition::default();
    }
    let Some(meta) = meta.filter(|m| m.source_url == url) else {
        return FetchCondition::default();
    };
    meta.validators.clone()
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
