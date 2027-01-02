use super::*;
use crate::config::{ConditionalFetchResult, FetchCondition, HttpValidators};
use crate::error::CantoError;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
enum MockResponse {
    Modified {
        body: String,
        validators: HttpValidators,
    },
    NotModified(HttpValidators),
    Err(String),
    Hang,
}

#[derive(Default)]
struct MockFetcher {
    responses: HashMap<String, MockResponse>,
    recorded: Arc<Mutex<Vec<(String, FetchCondition)>>>,
}

impl MockFetcher {
    fn from_map(responses: HashMap<String, MockResponse>) -> Self {
        Self {
            responses,
            recorded: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> Vec<(String, FetchCondition)> {
        self.recorded.lock().unwrap().clone()
    }
}

impl SourceFetcher for MockFetcher {
    async fn fetch(&self, url: &str) -> Result<String> {
        match self
            .fetch_conditional(url, &FetchCondition::default())
            .await?
        {
            ConditionalFetchResult::Modified { body, .. } => Ok(body),
            ConditionalFetchResult::NotModified(_) => {
                Err(CantoError::Config(format!("unexpected 304 for {url}")))
            }
        }
    }

    async fn fetch_conditional(
        &self,
        url: &str,
        condition: &FetchCondition,
    ) -> Result<ConditionalFetchResult> {
        self.recorded
            .lock()
            .unwrap()
            .push((url.to_string(), condition.clone()));
        match self.responses.get(url).cloned() {
            Some(MockResponse::Modified { body, validators }) => {
                Ok(ConditionalFetchResult::Modified { body, validators })
            }
            Some(MockResponse::NotModified(validators)) => {
                Ok(ConditionalFetchResult::NotModified(validators))
            }
            Some(MockResponse::Err(message)) => Err(CantoError::Config(message)),
            Some(MockResponse::Hang) => {
                tokio::time::sleep(Duration::from_secs(5)).await;
                Err(CantoError::Config("should have timed out".to_string()))
            }
            None => Err(CantoError::Config(format!("unexpected fetch of {url}"))),
        }
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("canto_cnip_{name}_{}_{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn modified(body: &str, etag: Option<&str>, last_modified: Option<&str>) -> MockResponse {
    MockResponse::Modified {
        body: body.to_string(),
        validators: HttpValidators {
            etag: etag.map(str::to_string),
            last_modified: last_modified.map(str::to_string),
        },
    }
}

#[test]
fn test_parses_comments_ipv6_bare_ip_host_bits_and_sorts() {
    let cidrs = parse_cn_ip_text(
        r#"
# comment
1.1.8.0/24
1.1.8.0/24
9.9.9.10
2400:3200::/32
not-a-cidr
1.2.4.9/24 extra
01.2.3.4/24
"#,
    )
    .unwrap();
    assert_eq!(
        cidrs,
        vec![
            "1.1.8.0/24".to_string(),
            "1.2.4.0/24".to_string(),
            "9.9.9.10/32".to_string(),
        ]
    );
}

#[test]
fn test_parse_rejects_empty_and_zero_prefix_or_full_space() {
    let err = parse_cn_ip_text("# none\n2400::/32\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("no valid IPv4 CIDRs"), "{err}");

    for bad in [
        "0.0.0.0/0\n",
        "1.1.8.0/24\n0.0.0.0/0\n",
        "1.2.3.4/0\n",
        "0.0.0.0/1\n128.0.0.0/1\n",
    ] {
        let err = parse_cn_ip_text(bad).unwrap_err().to_string();
        assert!(
            err.contains("/0") || err.contains("entire IPv4"),
            "unexpected error for {bad:?}: {err}"
        );
    }
}

#[test]
fn test_parse_merges_overlapping_adjacent_and_matches_hash() {
    assert_eq!(
        parse_cn_ip_text("1.1.9.0/24\n1.1.8.0/24\n").unwrap(),
        vec!["1.1.8.0/23".to_string()]
    );
    assert_eq!(
        parse_cn_ip_text("1.1.8.128/25\n1.1.8.5/24\n").unwrap(),
        vec!["1.1.8.0/24".to_string()]
    );
    assert_eq!(
        parse_cn_ip_text("1.1.9.0/24\n1.1.10.0/24\n").unwrap(),
        vec!["1.1.9.0/24".to_string(), "1.1.10.0/24".to_string()]
    );

    let split_reordered =
        parse_cn_ip_text("1.2.4.128/25\n1.1.9.0/24\n1.2.4.0/25\n1.1.8.0/24\n").unwrap();
    let merged = parse_cn_ip_text("1.1.8.0/23\n1.2.4.0/24\n").unwrap();
    assert_eq!(split_reordered, merged);
    assert_eq!(
        cn_ip_content_hash(&split_reordered),
        cn_ip_content_hash(&merged)
    );

    // Independent 64-bit FNV-1a vectors
    let single = vec!["1.1.8.0/24".to_string()];
    assert_eq!(format_canonical_cn_ip(&single), "1.1.8.0/24\n");
    assert_eq!(cn_ip_content_hash(&single), "deec0b6766f83f26");

    let pair = vec!["1.1.8.0/24".to_string(), "1.2.4.0/24".to_string()];
    assert_eq!(cn_ip_content_hash(&pair), "b4f41c6886ac60ae");
}

#[test]
fn test_resolve_cn_ip_urls_defaults_and_custom_dedup() {
    assert_eq!(
        resolve_cn_ip_urls(&[]).unwrap(),
        vec![
            "https://testingcf.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ip_list.txt"
                .to_string(),
            "https://fastly.jsdelivr.net/gh/juewuy/ShellCrash@master/bin/geodata/china_ip_list.txt"
                .to_string(),
            "https://raw.githubusercontent.com/juewuy/ShellCrash/master/bin/geodata/china_ip_list.txt"
                .to_string(),
        ]
    );

    assert_eq!(
        resolve_cn_ip_urls(&[
            " https://mirror1.example/a.txt ".to_string(),
            "http://mirror2.example/b.txt".to_string(),
            "https://mirror1.example/a.txt".to_string(),
        ])
        .unwrap(),
        vec![
            "https://mirror1.example/a.txt".to_string(),
            "http://mirror2.example/b.txt".to_string(),
        ]
    );
    assert!(resolve_cn_ip_urls(&["/local/path.txt".to_string()]).is_err());
}

#[tokio::test]
async fn test_load_uses_existing_file_without_fetch_and_checks_meta_hash() {
    let dir = temp_dir("existing");
    let cidrs = vec!["1.1.8.0/24".to_string(), "9.9.9.10/32".to_string()];
    fs::write(cn_ip_path(&dir), format_canonical_cn_ip(&cidrs)).unwrap();
    let hash = cn_ip_content_hash(&cidrs);
    write_cn_ip_meta(
        &cn_ip_meta_path(&dir),
        &CnIpMeta {
            source_url: "https://mirror1.example/cn.txt".to_string(),
            validators: HttpValidators {
                etag: Some("\"v1\"".to_string()),
                last_modified: None,
            },
            updated_at: "2026-01-01T00:00:00Z".to_string(),
            cidr_count: 2,
            content_hash: hash.clone(),
        },
    )
    .unwrap();

    let fetcher = MockFetcher::default();
    let loaded = load_cn_ip(&dir, &[], &fetcher).await.unwrap();
    assert_eq!(loaded.cidrs, cidrs);
    assert_eq!(loaded.content_hash, hash);
    assert!(!loaded.downloaded_on_startup);
    assert_eq!(
        loaded.active_source_url.as_deref(),
        Some("https://mirror1.example/cn.txt")
    );
    assert_eq!(loaded.updated_at_unix, Some(1_767_225_600));
    assert!(fetcher.calls().is_empty());

    // Hash mismatch ignores meta source_url & updated_at and falls back to file mtime.
    fs::write(cn_ip_path(&dir), "8.8.8.0/24\n").unwrap();
    let loaded_mismatch = load_cn_ip(&dir, &[], &fetcher).await.unwrap();
    assert!(loaded_mismatch.active_source_url.is_none());
    assert_ne!(loaded_mismatch.updated_at_unix, Some(1_767_225_600));
    assert!(loaded_mismatch.updated_at_unix.is_some());
    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_load_downloads_when_missing_or_unusable() {
    let dir = temp_dir("download");
    let fetcher = MockFetcher::from_map(HashMap::from([(
        DEFAULT_CN_IP_URLS[0].to_string(),
        modified("1.2.4.0/24\n# skip\n1.1.8.0/24\n", Some("\"e1\""), None),
    )]));
    let loaded = load_cn_ip(&dir, &[], &fetcher).await.unwrap();
    assert!(loaded.downloaded_on_startup);
    assert_eq!(loaded.cidrs, vec!["1.1.8.0/24", "1.2.4.0/24"]);
    assert_eq!(
        fs::read_to_string(cn_ip_path(&dir)).unwrap(),
        "1.1.8.0/24\n1.2.4.0/24\n"
    );
    let meta = read_cn_ip_meta(&cn_ip_meta_path(&dir)).unwrap();
    assert_eq!(meta.source_url, DEFAULT_CN_IP_URLS[0]);
    assert_eq!(meta.validators.etag.as_deref(), Some("\"e1\""));
    assert_eq!(meta.cidr_count, 2);
    assert_eq!(meta.content_hash, loaded.content_hash);

    // Unusable file triggers redownload.
    fs::write(cn_ip_path(&dir), "0.0.0.0/0\n").unwrap();
    assert!(read_cn_ip_file(&dir).is_err());
    let fetcher2 = MockFetcher::from_map(HashMap::from([(
        DEFAULT_CN_IP_URLS[0].to_string(),
        modified("8.8.8.0/24\n", None, None),
    )]));
    let redownloaded = load_cn_ip(&dir, &[], &fetcher2).await.unwrap();
    assert!(redownloaded.downloaded_on_startup);
    assert_eq!(redownloaded.cidrs, vec!["8.8.8.0/24"]);
    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_multi_source_failover_timeout_and_no_builtin_fallback_for_custom_urls() {
    let dir = temp_dir("failover");
    let custom = vec![
        "https://m1.example/cn.txt".to_string(),
        "https://m2.example/cn.txt".to_string(),
        "https://m3.example/cn.txt".to_string(),
    ];

    // m1 hangs (times out), m2 returns forbidden /0, m3 succeeds.
    let fetcher = MockFetcher::from_map(HashMap::from([
        (custom[0].clone(), MockResponse::Hang),
        (
            custom[1].clone(),
            modified("0.0.0.0/0\n", Some("\"bad\""), None),
        ),
        (
            custom[2].clone(),
            modified("1.1.8.0/24\n", Some("\"ok3\""), None),
        ),
    ]));
    let report = refresh_cn_ip_with_timeout(
        &dir,
        &custom,
        &[],
        false,
        &fetcher,
        Duration::from_millis(200),
        |_| Ok(()),
    )
    .await;
    assert_eq!(report.status, RefreshStatus::Applied, "{report:?}");
    assert_eq!(
        report.active_source_url.as_deref(),
        Some(custom[2].as_str())
    );
    assert_eq!(report.cidr_count, 1);
    assert!(report.message.contains("m1.example"), "{}", report.message);
    assert!(report.message.contains("timed out"), "{}", report.message);
    assert!(report.message.contains("m2.example"), "{}", report.message);

    // Oversized body triggers failover too.
    let oversized = format!("{}{}", "1.1.8.0/24\n", "a".repeat(MAX_CN_IP_BYTES + 1));
    let fetcher_big = MockFetcher::from_map(HashMap::from([
        (custom[0].clone(), modified(&oversized, None, None)),
        (custom[1].clone(), modified("2.2.2.0/24\n", None, None)),
    ]));
    let report_big = refresh_cn_ip_with_timeout(
        &dir,
        &custom,
        &["1.1.8.0/24".to_string()],
        false,
        &fetcher_big,
        Duration::from_secs(1),
        |_| Ok(()),
    )
    .await;
    assert_eq!(report_big.status, RefreshStatus::Applied, "{report_big:?}");
    assert_eq!(
        report_big.active_source_url.as_deref(),
        Some(custom[1].as_str())
    );

    // All custom candidates fail: never falls back to built-in URLs and leaves files intact.
    let txt_ino = fs::metadata(cn_ip_path(&dir)).unwrap().ino();
    let meta_ino = fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino();
    let fetcher_fail = MockFetcher::from_map(HashMap::from([
        (custom[0].clone(), MockResponse::Err("503".to_string())),
        (custom[1].clone(), MockResponse::Err("504".to_string())),
        (custom[2].clone(), MockResponse::Err("reset".to_string())),
    ]));
    let err = update_cn_ip(&dir, &custom, false, &fetcher_fail)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("m1.example") && err.contains("503"), "{err}");
    assert!(err.contains("m2.example") && err.contains("504"), "{err}");
    assert!(err.contains("m3.example") && err.contains("reset"), "{err}");
    assert!(fetcher_fail.calls().iter().all(|(u, _)| custom.contains(u)));
    assert_eq!(fs::metadata(cn_ip_path(&dir)).unwrap().ino(), txt_ino);
    assert_eq!(fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino(), meta_ino);
    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_conditional_fetch_drift_protection_force_and_zero_disk_writes() {
    let dir = temp_dir("conditional");
    let urls = vec![
        "https://m1.example/cn.txt".to_string(),
        "https://m2.example/cn.txt".to_string(),
    ];

    // Initial offline update writes canonical file + meta.
    let f1 = MockFetcher::from_map(HashMap::from([(
        urls[0].clone(),
        modified(
            "1.1.9.0/24\n1.1.8.0/24\n",
            Some("\"etag-1\""),
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
        ),
    )]));
    let r1 = update_cn_ip(&dir, &urls, false, &f1).await.unwrap();
    assert_eq!(r1.status, RefreshStatus::Applied, "{r1:?}");
    assert_eq!(r1.cidr_count, 1);
    assert_eq!(
        fs::read_to_string(cn_ip_path(&dir)).unwrap(),
        "1.1.8.0/23\n"
    );
    let meta1 = read_cn_ip_meta(&cn_ip_meta_path(&dir)).unwrap();
    let txt_ino = fs::metadata(cn_ip_path(&dir)).unwrap().ino();
    let meta_ino = fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino();

    // 304 Not Modified sends validators and performs zero disk writes.
    let f2 = MockFetcher::from_map(HashMap::from([(
        urls[0].clone(),
        MockResponse::NotModified(meta1.validators.clone()),
    )]));
    let mut nft_called = false;
    let r2 = refresh_cn_ip(&dir, &urls, &["1.1.8.0/23".to_string()], false, &f2, |_| {
        nft_called = true;
        Ok(())
    })
    .await;
    assert_eq!(r2.status, RefreshStatus::NotModified, "{r2:?}");
    assert!(!nft_called);
    assert_eq!(f2.calls()[0].1, meta1.validators);
    assert_eq!(fs::metadata(cn_ip_path(&dir)).unwrap().ino(), txt_ino);
    assert_eq!(fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino(), meta_ino);

    // Fallback to m2 must NOT leak m1's ETag/Last-Modified.
    let f3 = MockFetcher::from_map(HashMap::from([
        (urls[0].clone(), MockResponse::Err("down".to_string())),
        (
            urls[1].clone(),
            modified("1.1.8.0/24\n1.1.9.0/24\n", Some("\"etag-2\""), None),
        ),
    ]));
    let r3 = refresh_cn_ip(&dir, &urls, &["1.1.8.0/23".to_string()], false, &f3, |_| {
        nft_called = true;
        Ok(())
    })
    .await;
    assert_eq!(r3.status, RefreshStatus::Unchanged, "{r3:?}");
    assert!(!nft_called);
    assert_eq!(f3.calls()[0].1, meta1.validators);
    assert_eq!(f3.calls()[1].1, FetchCondition::default());
    assert_eq!(fs::metadata(cn_ip_path(&dir)).unwrap().ino(), txt_ino);
    // Metadata updated to m2 (source_url/etag changed), but updated_at preserved since content_hash matched.
    let meta3 = read_cn_ip_meta(&cn_ip_meta_path(&dir)).unwrap();
    assert_eq!(meta3.source_url, urls[1]);
    assert_eq!(meta3.updated_at, meta1.updated_at);

    // --force skips conditional headers; equivalent reordered/split list skips nft & cn_ip.txt write.
    // Using the same active source_url (m2) and validators also skips writing cn_ip.meta.json.
    let meta3_ino = fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino();
    let f4 = MockFetcher::from_map(HashMap::from([(
        urls[1].clone(),
        modified("1.1.9.0/24\n1.1.8.0/24\n", Some("\"etag-2\""), None),
    )]));
    let r4 = refresh_cn_ip(
        &dir,
        &urls[1..],
        &["1.1.8.0/23".to_string()],
        true,
        &f4,
        |_| {
            nft_called = true;
            Ok(())
        },
    )
    .await;
    assert_eq!(r4.status, RefreshStatus::Unchanged, "{r4:?}");
    assert!(!nft_called);
    assert_eq!(f4.calls()[0].1, FetchCondition::default());
    assert_eq!(fs::metadata(cn_ip_path(&dir)).unwrap().ino(), txt_ino);
    assert_eq!(
        fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino(),
        meta3_ino
    );

    // If current loaded list drifts from meta.content_hash (manual edit + SIGHUP), omit conditional headers.
    let f5 = MockFetcher::from_map(HashMap::from([(
        urls[1].clone(),
        modified("8.8.8.0/24\n", Some("\"etag-3\""), None),
    )]));
    let r5 = refresh_cn_ip(
        &dir,
        &urls[1..],
        &["2.2.2.0/24".to_string()],
        false,
        &f5,
        |_| Ok(()),
    )
    .await;
    assert_eq!(r5.status, RefreshStatus::Applied, "{r5:?}");
    assert_eq!(f5.calls()[0].1, FetchCondition::default());
    assert_ne!(
        fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino(),
        meta3_ino
    );

    // nft callback failure aborts without writing disk or falling back to next mirror.
    let txt_ino_before_fail = fs::metadata(cn_ip_path(&dir)).unwrap().ino();
    let meta_ino_before_fail = fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino();
    let f6 = MockFetcher::from_map(HashMap::from([
        (
            urls[0].clone(),
            modified("9.9.9.0/24\n", Some("\"etag-fail\""), None),
        ),
        (urls[1].clone(), modified("4.4.4.0/24\n", None, None)),
    ]));
    let r6 = refresh_cn_ip(&dir, &urls, &["8.8.8.0/24".to_string()], false, &f6, |_| {
        Err(CantoError::Network("nft boom".to_string()))
    })
    .await;
    assert_eq!(r6.status, RefreshStatus::Failed, "{r6:?}");
    assert!(r6.message.contains("nft boom"), "{}", r6.message);
    assert!(r6.active_source_url.is_none());
    assert_eq!(f6.calls().len(), 1);
    assert_eq!(
        fs::metadata(cn_ip_path(&dir)).unwrap().ino(),
        txt_ino_before_fail
    );
    assert_eq!(
        fs::metadata(cn_ip_meta_path(&dir)).unwrap().ino(),
        meta_ino_before_fail
    );

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_review_edge_cases_startup_fallback_note_force_304_and_meta_sync() {
    // 1. Startup download fallback exposes fallback summary in startup_note.
    let dir_boot = temp_dir("boot_fallback_note");
    let urls = vec![
        "https://m1.example/cn.txt".to_string(),
        "https://m2.example/cn.txt".to_string(),
    ];
    let f_boot = MockFetcher::from_map(HashMap::from([
        (urls[0].clone(), MockResponse::Err("503 down".to_string())),
        (
            urls[1].clone(),
            modified("1.1.8.0/24\n", Some("\"ok\""), None),
        ),
    ]));
    let loaded = load_cn_ip(&dir_boot, &urls, &f_boot).await.unwrap();
    assert!(loaded.downloaded_on_startup);
    let note = loaded.startup_note.unwrap_or_default();
    assert!(
        note.contains("m1.example") && note.contains("503 down"),
        "{note}"
    );

    // 2. on_before_commit failure after fallback preserves fallback summary and clears active_source_url.
    let f_nft = MockFetcher::from_map(HashMap::from([
        (urls[0].clone(), MockResponse::Err("timeout".to_string())),
        (
            urls[1].clone(),
            modified("2.2.2.0/24\n", Some("\"v2\""), None),
        ),
    ]));
    let nft_err = refresh_cn_ip(
        &dir_boot,
        &urls,
        &["1.1.8.0/24".to_string()],
        false,
        &f_nft,
        |_| Err(CantoError::Network("nft failed".to_string())),
    )
    .await;
    assert_eq!(nft_err.status, RefreshStatus::Failed, "{nft_err:?}");
    assert!(nft_err.active_source_url.is_none());
    assert!(
        nft_err.message.contains("m1.example"),
        "{}",
        nft_err.message
    );
    assert!(
        nft_err.message.contains("nft failed"),
        "{}",
        nft_err.message
    );

    // 3. Unexpected empty 304 under --force fails instead of clearing saved validators.
    let meta_before = read_cn_ip_meta(&cn_ip_meta_path(&dir_boot)).unwrap();
    let f_force_304 = MockFetcher::from_map(HashMap::from([(
        urls[0].clone(),
        MockResponse::NotModified(HttpValidators::default()),
    )]));
    let force_304_res = refresh_cn_ip(
        &dir_boot,
        &urls[..1],
        &["1.1.8.0/24".to_string()],
        true,
        &f_force_304,
        |_| Ok(()),
    )
    .await;
    assert_eq!(
        force_304_res.status,
        RefreshStatus::Failed,
        "{force_304_res:?}"
    );
    assert_eq!(
        read_cn_ip_meta(&cn_ip_meta_path(&dir_boot)).unwrap(),
        meta_before
    );
    fs::remove_dir_all(&dir_boot).ok();

    // 4. Online write failure leaves disk [A] and meta absent; later Unchanged [B] must NOT
    // write meta pointing to unpersisted [B] while disk still holds [A].
    let dir_sync = temp_dir("meta_disk_sync");
    fs::write(cn_ip_path(&dir_sync), "8.8.8.0/24\n").unwrap();
    let f_unchanged = MockFetcher::from_map(HashMap::from([(
        urls[0].clone(),
        modified("1.1.8.0/24\n", Some("\"b-etag\""), None),
    )]));
    let r_unchanged = refresh_cn_ip(
        &dir_sync,
        &urls[..1],
        &["1.1.8.0/24".to_string()],
        false,
        &f_unchanged,
        |_| Ok(()),
    )
    .await;
    assert_eq!(
        r_unchanged.status,
        RefreshStatus::Unchanged,
        "{r_unchanged:?}"
    );
    assert!(
        !cn_ip_meta_path(&dir_sync).exists(),
        "cn_ip.meta.json must not point at [1.1.8.0/24] while disk still holds [8.8.8.0/24]"
    );
    fs::remove_dir_all(&dir_sync).ok();
}

#[tokio::test]
async fn test_unexpected_304_without_local_file_fails_over_to_next_candidate() {
    let dir = temp_dir("unexpected_304");
    let urls = vec![
        "https://m1.example/cn.txt".to_string(),
        "https://m2.example/cn.txt".to_string(),
    ];
    let fetcher = MockFetcher::from_map(HashMap::from([
        (
            urls[0].clone(),
            MockResponse::NotModified(HttpValidators {
                etag: Some("\"unexpected\"".to_string()),
                last_modified: None,
            }),
        ),
        (
            urls[1].clone(),
            modified("1.1.8.0/24\n", Some("\"ok2\""), None),
        ),
    ]));

    let report = update_cn_ip(&dir, &urls, false, &fetcher).await.unwrap();
    assert_eq!(report.status, RefreshStatus::Applied, "{report:?}");
    assert_eq!(report.cidr_count, 1);
    assert_eq!(report.active_source_url.as_deref(), Some(urls[1].as_str()));
    assert!(report.message.contains("304"), "{}", report.message);
    assert!(report.message.contains(&urls[0]), "{}", report.message);
    assert_eq!(
        fs::read_to_string(cn_ip_path(&dir)).unwrap(),
        "1.1.8.0/24\n"
    );

    // Same behavior for startup load_cn_ip when cn_ip.txt is missing.
    let dir_load = temp_dir("unexpected_304_load");
    let loaded = load_cn_ip(&dir_load, &urls, &fetcher).await.unwrap();
    assert!(loaded.downloaded_on_startup);
    assert_eq!(loaded.cidrs, vec!["1.1.8.0/24"]);
    assert_eq!(loaded.active_source_url.as_deref(), Some(urls[1].as_str()));

    fs::remove_dir_all(&dir).ok();
    fs::remove_dir_all(&dir_load).ok();
}

#[tokio::test]
async fn test_disk_write_failure_offline_errors_and_online_reports_applied_without_meta() {
    let dir = temp_dir("write_failure");
    let urls = vec!["https://m1.example/cn.txt".to_string()];
    // Replacing a directory with a file via rename deterministically fails on Unix (even as root).
    fs::create_dir_all(cn_ip_path(&dir)).unwrap();

    let fetcher = MockFetcher::from_map(HashMap::from([(
        urls[0].clone(),
        modified("1.1.8.0/24\n1.1.9.0/24\n", Some("\"e1\""), None),
    )]));

    // Offline update returns Err and does not create cn_ip.meta.json.
    let offline_err = update_cn_ip(&dir, &urls, false, &fetcher)
        .await
        .unwrap_err()
        .to_string();
    assert!(offline_err.contains("Failed to"), "{offline_err}");
    assert!(!cn_ip_meta_path(&dir).exists());

    // Online refresh already updated @cnip via callback: stays Applied, truthful cidr_count,
    // skips writing cn_ip.meta.json, and appends persistence warning to message.
    let mut nft_updated = false;
    let online = refresh_cn_ip(
        &dir,
        &urls,
        &["8.8.8.0/24".to_string()],
        false,
        &fetcher,
        |_| {
            nft_updated = true;
            Ok(())
        },
    )
    .await;
    assert!(nft_updated);
    assert_eq!(online.status, RefreshStatus::Applied, "{online:?}");
    assert!(online.updated_nft);
    assert_eq!(online.cidr_count, 1);
    assert_eq!(online.applied_cidrs, Some(vec!["1.1.8.0/23".to_string()]));
    assert!(
        online.message.contains("failed to persist cn_ip.txt"),
        "{}",
        online.message
    );
    assert!(!cn_ip_meta_path(&dir).exists());
    assert!(!dir.join("cn_ip.txt.next").exists());

    fs::remove_dir_all(&dir).ok();
}
