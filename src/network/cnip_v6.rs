use std::net::Ipv6Addr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tracing::warn;

use crate::config::SourceFetcher;
use crate::error::{CantoError, Result};
use crate::network::cnip::{
    CN_IP_CANDIDATE_TIMEOUT, CnIpRefreshReport, CnIpSpec, LoadedCnIp, load_cn_ip_for_spec,
    matched_cn_ip_source_url_for_spec, read_cn_ip_file_for_spec, refresh_cn_ip_for_spec,
    resolve_cn_ip_urls_for_spec, update_cn_ip_for_spec, validate_cn_ip_urls_for_field,
};

pub const CN_IPV6_FILE: &str = "cn_ipv6.txt";
pub const CN_IPV6_META_FILE: &str = "cn_ipv6.meta.json";
pub const DEFAULT_CN_IPV6_URLS: &[&str] = &[
    "https://testingcf.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ipv6_list.txt",
    "https://fastly.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ipv6_list.txt",
    "https://raw.githubusercontent.com/juewuy/ShellCrash/master/bin/geodata/china_ipv6_list.txt",
];

pub(crate) const CN_IPV6_SPEC: CnIpSpec = CnIpSpec {
    file_name: CN_IPV6_FILE,
    meta_file_name: CN_IPV6_META_FILE,
    field_name: "network.cn_ipv6_urls",
    label: "CN IPv6",
    default_urls: DEFAULT_CN_IPV6_URLS,
    parse_text: parse_cn_ipv6_text,
};

pub fn cn_ipv6_path(work_dir: &Path) -> PathBuf {
    work_dir.join(CN_IPV6_FILE)
}

pub fn cn_ipv6_meta_path(work_dir: &Path) -> PathBuf {
    work_dir.join(CN_IPV6_META_FILE)
}

pub fn validate_cn_ipv6_urls(urls: &[String]) -> Result<Vec<String>> {
    validate_cn_ip_urls_for_field(urls, "network.cn_ipv6_urls")
}

pub fn resolve_cn_ipv6_urls(configured: &[String]) -> Result<Vec<String>> {
    resolve_cn_ip_urls_for_spec(&CN_IPV6_SPEC, configured)
}

pub fn matched_cn_ipv6_source_url(work_dir: &Path, cidrs: &[String]) -> Option<String> {
    matched_cn_ip_source_url_for_spec(&CN_IPV6_SPEC, work_dir, cidrs)
}

pub fn read_cn_ipv6_file(work_dir: &Path) -> Result<Option<Vec<String>>> {
    read_cn_ip_file_for_spec(&CN_IPV6_SPEC, work_dir)
}

pub async fn load_cn_ipv6(
    work_dir: &Path,
    configured_urls: &[String],
    fetcher: &impl SourceFetcher,
) -> Result<LoadedCnIp> {
    load_cn_ip_for_spec(&CN_IPV6_SPEC, work_dir, configured_urls, fetcher).await
}

pub async fn update_cn_ipv6(
    work_dir: &Path,
    configured_urls: &[String],
    force: bool,
    fetcher: &impl SourceFetcher,
) -> Result<CnIpRefreshReport> {
    update_cn_ip_for_spec(&CN_IPV6_SPEC, work_dir, configured_urls, force, fetcher).await
}

pub async fn refresh_cn_ipv6<F, H>(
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
    refresh_cn_ipv6_with_timeout(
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

pub async fn refresh_cn_ipv6_with_timeout<F, H>(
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
        &CN_IPV6_SPEC,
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

/// Parses, normalizes, merges overlapping/adjacent 128-bit IPv6 intervals,
/// rejects `::/0` (including multi-range merges covering full space), and formats
/// minimal RFC 5952 CIDRs.
pub fn parse_cn_ipv6_text(text: &str) -> Result<Vec<String>> {
    let mut intervals: Vec<(u128, u128)> = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let token = trimmed.split_whitespace().next().unwrap_or(trimmed);
        match parse_ipv6_cidr_or_addr(token, idx + 1)? {
            Some((start, end)) => intervals.push((start, end)),
            None => {
                warn!("Skipping invalid CN IPv6 CIDR on line {}: {token}", idx + 1);
            }
        }
    }
    if intervals.is_empty() {
        return Err(CantoError::Config(
            "cn_ipv6.txt contains no valid IPv6 CIDRs".to_string(),
        ));
    }

    let merged = merge_intervals_u128(intervals);
    if merged
        .iter()
        .any(|&(start, end)| start == 0 && end == u128::MAX)
    {
        return Err(CantoError::Config(
            "cn_ipv6.txt covers the entire IPv6 space (::/0); refusing to bypass all IPv6 traffic"
                .to_string(),
        ));
    }

    Ok(decompose_intervals_u128(&merged))
}

fn parse_ipv6_cidr_or_addr(token: &str, line_no: usize) -> Result<Option<(u128, u128)>> {
    if !token.contains(':') {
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
            if prefix > 128 {
                return Ok(None);
            }
            (ip, prefix)
        }
        None => (token, 128),
    };

    let Ok(addr) = ip_str.parse::<Ipv6Addr>() else {
        return Ok(None);
    };

    if prefix == 0 {
        return Err(CantoError::Config(format!(
            "cn_ipv6.txt line {line_no} contains forbidden /0 CIDR '{token}'; refusing to bypass all IPv6 traffic"
        )));
    }

    let ip = u128::from(addr);
    let mask = !0u128 << (128 - prefix);
    let network = ip & mask;
    if network != ip {
        warn!(
            "Normalized non-canonical CN IPv6 CIDR on line {line_no}: {token} -> {}/{prefix}",
            Ipv6Addr::from(network)
        );
    }
    let end = network | !mask;
    Ok(Some((network, end)))
}

fn merge_intervals_u128(mut intervals: Vec<(u128, u128)>) -> Vec<(u128, u128)> {
    intervals.sort_unstable();
    let mut merged: Vec<(u128, u128)> = Vec::with_capacity(intervals.len());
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

fn decompose_intervals_u128(merged: &[(u128, u128)]) -> Vec<String> {
    let mut out = Vec::new();
    for &(start, end) in merged {
        let mut cursor = start;
        loop {
            let align_shift = if cursor == 0 {
                127
            } else {
                cursor.trailing_zeros().min(127)
            };
            let remaining = (end - cursor) + 1;
            let max_block_shift = 127 - remaining.leading_zeros();
            let shift = align_shift.min(max_block_shift);
            let prefix = 128 - shift as u8;
            out.push(format!("{}/{prefix}", Ipv6Addr::from(cursor)));
            let block_end = cursor | ((1u128 << shift) - 1);
            if block_end == end {
                break;
            }
            cursor = block_end + 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConditionalFetchResult, FetchCondition, HttpValidators, RefreshStatus};
    use crate::network::cnip::{
        CnIpMeta, cn_ip_content_hash, format_canonical_cn_ip, read_cn_ip_meta, write_cn_ip_meta,
    };
    use std::collections::HashMap;
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Clone)]
    enum MockResp {
        Modified {
            body: String,
            validators: HttpValidators,
        },
        NotModified(HttpValidators),
        Err(String),
    }

    #[derive(Default)]
    struct MockFetcher {
        responses: HashMap<String, MockResp>,
        calls: Arc<Mutex<Vec<(String, FetchCondition)>>>,
    }

    impl SourceFetcher for MockFetcher {
        async fn fetch(&self, url: &str) -> Result<String> {
            match self
                .fetch_conditional(url, &FetchCondition::default())
                .await?
            {
                ConditionalFetchResult::Modified { body, .. } => Ok(body),
                ConditionalFetchResult::NotModified(_) => {
                    Err(CantoError::Config("unexpected 304".to_string()))
                }
            }
        }

        async fn fetch_conditional(
            &self,
            url: &str,
            condition: &FetchCondition,
        ) -> Result<ConditionalFetchResult> {
            self.calls
                .lock()
                .unwrap()
                .push((url.to_string(), condition.clone()));
            match self.responses.get(url).cloned() {
                Some(MockResp::Modified { body, validators }) => {
                    Ok(ConditionalFetchResult::Modified { body, validators })
                }
                Some(MockResp::NotModified(v)) => Ok(ConditionalFetchResult::NotModified(v)),
                Some(MockResp::Err(msg)) => Err(CantoError::Config(msg)),
                None => Err(CantoError::Config(format!("unexpected fetch {url}"))),
            }
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "canto_cnipv6_{name}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_parse_cn_ipv6_normalizes_merges_and_formats_rfc5952() {
        let parsed = parse_cn_ipv6_text(
            r#"
# comments and IPv4 lines are skipped
1.1.8.0/24
2408:0800:0000:0000::1/32
2408:0801::/32
2400:3200:0000::/32
2001:0DB8:0000:0000:0000:0000:0000:0001
2408:800::/33
not-valid
240e::/012
"#,
        )
        .unwrap();
        assert_eq!(
            parsed,
            vec![
                "2001:db8::1/128".to_string(),
                "2400:3200::/32".to_string(),
                "2408:800::/31".to_string(),
            ]
        );

        // Edge case: high end of 128-bit space (8000::/1 and ffff...ffff/128) without overflow
        let high = parse_cn_ipv6_text("8000::/1\n").unwrap();
        assert_eq!(high, vec!["8000::/1".to_string()]);
        let max_host = parse_cn_ipv6_text("ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff/128\n").unwrap();
        assert_eq!(
            max_host,
            vec!["ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff/128".to_string()]
        );
        let low_half = parse_cn_ipv6_text("::/1\n").unwrap();
        assert_eq!(low_half, vec!["::/1".to_string()]);

        // Order-independent hash equality
        let split = parse_cn_ipv6_text("2408:801::/32\n2408:800::/32\n").unwrap();
        let merged = parse_cn_ipv6_text("2408:800::/31\n").unwrap();
        assert_eq!(split, merged);
        assert_eq!(cn_ip_content_hash(&split), cn_ip_content_hash(&merged));
    }

    #[test]
    fn test_parse_cn_ipv6_rejects_empty_and_zero_or_full_space() {
        let err = parse_cn_ipv6_text("# empty\n1.1.8.0/24\n")
            .unwrap_err()
            .to_string();
        assert!(err.contains("no valid IPv6 CIDRs"), "{err}");

        for bad in [
            "::/0\n",
            "2400:3200::/32\n::/0\n",
            "2400::1/0\n",
            "::/1\n8000::/1\n",
            "::/2\n4000::/2\n8000::/1\n",
        ] {
            let err = parse_cn_ipv6_text(bad).unwrap_err().to_string();
            assert!(
                err.contains("/0") || err.contains("entire IPv6"),
                "unexpected error for {bad:?}: {err}"
            );
        }
    }

    #[test]
    fn test_resolve_cn_ipv6_urls_defaults_and_custom_dedup() {
        assert_eq!(
            resolve_cn_ipv6_urls(&[]).unwrap(),
            vec![
                "https://testingcf.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ipv6_list.txt"
                    .to_string(),
                "https://fastly.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ipv6_list.txt"
                    .to_string(),
                "https://raw.githubusercontent.com/juewuy/ShellCrash/master/bin/geodata/china_ipv6_list.txt"
                    .to_string(),
            ]
        );
        assert_eq!(
            resolve_cn_ipv6_urls(&[
                "https://m1.example/v6.txt".to_string(),
                "https://m1.example/v6.txt".to_string(),
                "http://m2.example/v6.txt".to_string(),
            ])
            .unwrap(),
            vec![
                "https://m1.example/v6.txt".to_string(),
                "http://m2.example/v6.txt".to_string(),
            ]
        );
    }

    #[tokio::test]
    async fn test_cn_ipv6_304_zero_write_2mib_limit_and_three_source_failover() {
        let dir = temp_dir("failover_304");
        let u1 = DEFAULT_CN_IPV6_URLS[0].to_string();
        let u2 = DEFAULT_CN_IPV6_URLS[1].to_string();
        let u3 = DEFAULT_CN_IPV6_URLS[2].to_string();

        // Failover: u1 network error, u2 oversized (> 2 MiB), u3 succeeds
        let oversized = "2408:800::/32\n".repeat(200_000);
        assert!(oversized.len() > 2 * 1024 * 1024);
        let mut responses = HashMap::new();
        responses.insert(u1.clone(), MockResp::Err("connection reset".to_string()));
        responses.insert(
            u2.clone(),
            MockResp::Modified {
                body: oversized,
                validators: HttpValidators::default(),
            },
        );
        responses.insert(
            u3.clone(),
            MockResp::Modified {
                body: "2408:801::/32\n2408:800::/32\n".to_string(),
                validators: HttpValidators {
                    etag: Some("\"v6-1\"".to_string()),
                    last_modified: None,
                },
            },
        );
        let fetcher = MockFetcher {
            responses,
            calls: Arc::new(Mutex::new(Vec::new())),
        };

        let loaded = load_cn_ipv6(&dir, &[], &fetcher).await.unwrap();
        assert_eq!(loaded.cidrs, vec!["2408:800::/31".to_string()]);
        assert_eq!(loaded.active_source_url.as_deref(), Some(u3.as_str()));
        assert!(loaded.downloaded_on_startup);
        let meta = read_cn_ip_meta(&cn_ipv6_meta_path(&dir)).unwrap();
        assert_eq!(meta.source_url, u3);
        assert_eq!(meta.cidr_count, 1);

        // Conditional 304 zero-write check
        let txt_path = cn_ipv6_path(&dir);
        let before_ino = fs::metadata(&txt_path).unwrap().ino();
        let mut res_304 = HashMap::new();
        res_304.insert(
            u3.clone(),
            MockResp::NotModified(HttpValidators {
                etag: Some("\"v6-1\"".to_string()),
                last_modified: None,
            }),
        );
        let fetcher_304 = MockFetcher {
            responses: res_304,
            calls: Arc::new(Mutex::new(Vec::new())),
        };
        let report = refresh_cn_ipv6(
            &dir,
            std::slice::from_ref(&u3),
            &loaded.cidrs,
            false,
            &fetcher_304,
            |_| panic!("304 must not invoke nft callback"),
        )
        .await;
        assert_eq!(report.status, RefreshStatus::NotModified, "{report:?}");
        assert!(!report.updated_nft);
        assert_eq!(fs::metadata(&txt_path).unwrap().ino(), before_ino);
        let calls = fetcher_304.calls.lock().unwrap();
        assert_eq!(calls[0].1.etag.as_deref(), Some("\"v6-1\""));

        // Oversized on-disk file is rejected by read_cn_ipv6_file
        fs::write(&txt_path, "2408::/32\n".repeat(250_000)).unwrap();
        assert!(
            read_cn_ipv6_file(&dir)
                .unwrap_err()
                .to_string()
                .contains("exceeds")
        );

        // matched_cn_ipv6_source_url matches only when content_hash matches
        let cidrs = vec!["2400:3200::/32".to_string()];
        fs::write(&txt_path, format_canonical_cn_ip(&cidrs)).unwrap();
        write_cn_ip_meta(
            &cn_ipv6_meta_path(&dir),
            &CnIpMeta {
                source_url: "https://custom.example/v6.txt".to_string(),
                validators: HttpValidators::default(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
                cidr_count: 1,
                content_hash: cn_ip_content_hash(&cidrs),
            },
        )
        .unwrap();
        assert_eq!(
            matched_cn_ipv6_source_url(&dir, &cidrs).as_deref(),
            Some("https://custom.example/v6.txt")
        );
        assert!(matched_cn_ipv6_source_url(&dir, &["2408::/32".to_string()]).is_none());

        fs::remove_dir_all(&dir).ok();
    }
}
