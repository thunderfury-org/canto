use super::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

#[derive(Clone, Default)]
struct ConditionalMockFetcher {
    responses: Arc<Mutex<Vec<Result<ConditionalFetchResult>>>>,
    seen_conditions: Arc<Mutex<Vec<(String, FetchCondition)>>>,
}

impl ConditionalMockFetcher {
    fn with_responses(responses: Vec<Result<ConditionalFetchResult>>) -> Self {
        Self {
            responses: Arc::new(Mutex::new(responses)),
            seen_conditions: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn taken_conditions(&self) -> Vec<(String, FetchCondition)> {
        self.seen_conditions.lock().unwrap().clone()
    }
}

impl SourceFetcher for ConditionalMockFetcher {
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
        self.seen_conditions
            .lock()
            .unwrap()
            .push((url.to_string(), condition.clone()));
        let mut guard = self.responses.lock().unwrap();
        if guard.is_empty() {
            return Err(CantoError::Config(format!("unexpected fetch of {url}")));
        }
        guard.remove(0)
    }
}

struct FakeFetcher {
    responses: HashMap<String, std::result::Result<String, String>>,
}

impl SourceFetcher for FakeFetcher {
    async fn fetch(&self, url: &str) -> Result<String> {
        match self.responses.get(url) {
            Some(Ok(body)) => Ok(body.clone()),
            Some(Err(message)) => Err(CantoError::Config(message.clone())),
            None => Err(CantoError::Config(format!("unexpected fetch of {url}"))),
        }
    }
}

fn temp_test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "canto_runtime_engine_{name}_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
fn file_inode(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).unwrap().ino()
}

#[cfg(not(unix))]
fn file_inode(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

fn modified(body: &str, etag: Option<&str>, last_modified: Option<&str>) -> ConditionalFetchResult {
    ConditionalFetchResult::Modified {
        body: body.to_string(),
        validators: HttpValidators {
            etag: etag.map(str::to_string),
            last_modified: last_modified.map(str::to_string),
        },
    }
}

fn not_modified(etag: Option<&str>, last_modified: Option<&str>) -> ConditionalFetchResult {
    ConditionalFetchResult::NotModified(HttpValidators {
        etag: etag.map(str::to_string),
        last_modified: last_modified.map(str::to_string),
    })
}

#[tokio::test]
async fn test_prepare_initial_with_valid_url_source() {
    let dir = temp_test_dir("init_ok");
    let url = "https://config.example/source.json";
    let fetcher = ConditionalMockFetcher::with_responses(vec![Ok(modified(
        r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"direct","type":"direct"}]}"#,
        Some("\"v1\""),
        Some("Mon, 01 Jan 2024 00:00:00 GMT"),
    ))]);
    let runtime_path = dir.join("config.json");
    let locator = SourceLocator::parse(url).unwrap();
    let engine = RuntimeConfigEngine::new(
        locator,
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher,
        crate::config::validator::NoopValidator,
    );

    let report = engine.prepare_initial_detailed().await.unwrap();
    assert_eq!(report.load_source, StartupLoadSource::Live);
    assert!(report.fallback_error.is_none());
    assert_eq!(report.overlayed["inbounds"][0]["tag"], "mixed-in");

    assert!(runtime_path.exists());
    assert!(engine.cache_path().exists());
    let meta = read_source_cache_meta(engine.meta_path()).unwrap();
    assert_eq!(meta.source_url, url);
    assert_eq!(meta.validators.etag.as_deref(), Some("\"v1\""));
    assert_eq!(
        meta.validators.last_modified.as_deref(),
        Some("Mon, 01 Jan 2024 00:00:00 GMT")
    );

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_prepare_initial_304_reapplies_updated_overlay_from_cache() {
    let dir = temp_test_dir("init_304");
    let url = "https://config.example/source.json";
    let runtime_path = dir.join("config.json");
    let raw = r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"direct","type":"direct"}]}"#;
    let engine1 = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings {
            tproxy_port: 7893,
            ..NetworkSettings::default()
        },
        dir.clone(),
        runtime_path.clone(),
        ConditionalMockFetcher::with_responses(vec![Ok(modified(raw, Some("\"v1\""), None))]),
        crate::config::validator::NoopValidator,
    );
    engine1.prepare_initial_detailed().await.unwrap();

    let second_fetcher =
        ConditionalMockFetcher::with_responses(vec![Ok(not_modified(Some("\"v1\""), None))]);
    let engine2 = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings {
            tproxy_port: 17893,
            ..NetworkSettings::default()
        },
        dir.clone(),
        runtime_path.clone(),
        second_fetcher.clone(),
        crate::config::validator::NoopValidator,
    );
    let report = engine2.prepare_initial_detailed().await.unwrap();
    assert_eq!(report.load_source, StartupLoadSource::Live);
    assert_eq!(report.overlayed["inbounds"][1]["listen_port"], 17893);
    assert_eq!(
        second_fetcher.taken_conditions()[0].1.etag.as_deref(),
        Some("\"v1\"")
    );

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_prepare_initial_cache_fallback_and_missing_cache_error() {
    let dir = temp_test_dir("init_fallback");
    let url = "https://config.example/source.json";
    let runtime_path = dir.join("config.json");

    let engine_no_cache = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        ConditionalMockFetcher::with_responses(vec![Err(CantoError::Config(
            "network down".to_string(),
        ))]),
        crate::config::validator::NoopValidator,
    );
    assert!(engine_no_cache.prepare_initial_detailed().await.is_err());

    let engine_seed = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        ConditionalMockFetcher::with_responses(vec![Ok(modified(
            r#"{"outbounds":[{"tag":"cached","type":"direct"}]}"#,
            Some("\"v1\""),
            None,
        ))]),
        crate::config::validator::NoopValidator,
    );
    engine_seed.prepare_initial_detailed().await.unwrap();

    let engine_fallback = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        ConditionalMockFetcher::with_responses(vec![Err(CantoError::Config(
            "wan not ready".to_string(),
        ))]),
        crate::config::validator::NoopValidator,
    );
    let report = engine_fallback.prepare_initial_detailed().await.unwrap();
    assert_eq!(report.load_source, StartupLoadSource::CacheFallback);
    assert!(report.fallback_error.unwrap().contains("wan not ready"));
    assert_eq!(report.overlayed["outbounds"][0]["tag"], "cached");

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_prepare_initial_fails_and_cleans_up_on_validator_error() {
    let dir = temp_test_dir("init_fail");
    let url = "https://config.example/source.json";
    let fetcher = FakeFetcher {
        responses: HashMap::from([(
            url.to_string(),
            Ok(r#"{"inbounds":[{"type":"tun","tag":"tun-in"}]}"#.to_string()),
        )]),
    };
    let runtime_path = dir.join("config.json");
    let locator = SourceLocator::parse(url).unwrap();
    let engine = RuntimeConfigEngine::new(
        locator,
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher,
        |_: &Path| {
            Err(CantoError::Config(
                "syntax error in sing-box check".to_string(),
            ))
        },
    );

    let err = engine.prepare_initial().await.unwrap_err();
    assert!(err.to_string().contains("syntax error"));
    assert!(!runtime_path.exists());
    assert!(!dir.join("config.json.next").exists());
    assert!(!engine.cache_path().exists());
    assert!(!engine.meta_path().exists());

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_refresh_304_unchanged_force_and_url_change() {
    let dir = temp_test_dir("refresh_cond");
    let url = "https://config.example/source.json";
    let payload_v1 = r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"v1","type":"direct"}]}"#;
    let runtime_path = dir.join("config.json");

    let fetcher = ConditionalMockFetcher::with_responses(vec![
        Ok(modified(payload_v1, Some("\"v1\""), Some("lm-1"))),
        Ok(not_modified(Some("\"v1\""), Some("lm-1"))),
        Ok(modified(payload_v1, Some("\"v1-new-etag\""), Some("lm-1"))),
    ]);

    let engine = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher.clone(),
        crate::config::validator::NoopValidator,
    );
    engine.prepare_initial_detailed().await.unwrap();
    let initial_meta_ino = file_inode(engine.meta_path());
    let initial_cache_ino = file_inode(engine.cache_path());
    let initial_cfg_ino = file_inode(&runtime_path);

    let not_mod = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(not_mod.status, RefreshStatus::NotModified, "{not_mod:?}");
    assert_eq!(file_inode(engine.meta_path()), initial_meta_ino);
    assert_eq!(file_inode(engine.cache_path()), initial_cache_ino);
    assert_eq!(file_inode(&runtime_path), initial_cfg_ino);
    assert_eq!(
        fetcher.taken_conditions()[1].1,
        HttpValidators {
            etag: Some("\"v1\"".to_string()),
            last_modified: Some("lm-1".to_string()),
        }
    );

    let forced = engine.refresh_detailed(true, |_| Ok(())).await;
    assert_eq!(forced.status, RefreshStatus::Unchanged, "{forced:?}");
    assert!(fetcher.taken_conditions()[2].1.is_empty());
    let updated_meta = read_source_cache_meta(engine.meta_path()).unwrap();
    assert_eq!(
        updated_meta.validators.etag.as_deref(),
        Some("\"v1-new-etag\"")
    );
    assert_eq!(file_inode(engine.cache_path()), initial_cache_ino);
    assert_eq!(file_inode(&runtime_path), initial_cfg_ino);

    // Changing URL must NOT send previous URL's ETag.
    let other_url = "https://other.example/source.json";
    let other_fetcher = ConditionalMockFetcher::with_responses(vec![Ok(modified(
        payload_v1,
        Some("\"other-v1\""),
        None,
    ))]);
    let engine_other = RuntimeConfigEngine::new(
        SourceLocator::parse(other_url).unwrap(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        other_fetcher.clone(),
        crate::config::validator::NoopValidator,
    );
    let other_res = engine_other.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(other_res.status, RefreshStatus::Unchanged, "{other_res:?}");
    assert!(other_fetcher.taken_conditions()[0].1.is_empty());
    assert_eq!(
        read_source_cache_meta(engine_other.meta_path())
            .unwrap()
            .source_url,
        other_url
    );

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_unchanged_overlaid_diff_syncs_cache_and_meta_for_startup_304() {
    let dir = temp_test_dir("unchanged_overlaid_diff");
    let url = "https://config.example/source.json";
    let runtime_path = dir.join("config.json");
    let r1 = r#"{"inbounds":[{"type":"tun","tag":"tun-1"}],"outbounds":[{"tag":"direct","type":"direct"}]}"#;
    let r2 = r#"{"inbounds":[{"type":"tun","tag":"tun-2"}],"outbounds":[{"tag":"direct","type":"direct"}]}"#;

    let engine = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        ConditionalMockFetcher::with_responses(vec![
            Ok(modified(r1, Some("\"e1\""), None)),
            Ok(modified(r2, Some("\"e2\""), None)),
            Ok(not_modified(Some("\"e2\""), None)),
        ]),
        crate::config::validator::NoopValidator,
    );
    engine.prepare_initial_detailed().await.unwrap();
    let cfg_ino = file_inode(&runtime_path);

    // Only overlaid `inbounds` changed: runtime config is unchanged, yet cache & meta must advance together.
    let res = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(res.status, RefreshStatus::Unchanged, "{res:?}");
    assert_eq!(file_inode(&runtime_path), cfg_ino);
    let cached = read_source_cache(engine.cache_path()).unwrap();
    assert_eq!(cached["inbounds"][0]["tag"], "tun-2");
    assert_eq!(
        read_source_cache_meta(engine.meta_path())
            .unwrap()
            .validators
            .etag
            .as_deref(),
        Some("\"e2\"")
    );

    // Subsequent startup 304 must see R2 (not stale R1).
    let init = engine.prepare_initial_detailed().await.unwrap();
    assert_eq!(init.load_source, StartupLoadSource::Live);
    assert_eq!(
        read_source_cache(engine.cache_path()).unwrap()["inbounds"][0]["tag"],
        "tun-2"
    );

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_unchanged_restores_missing_source_cache_file() {
    let dir = temp_test_dir("restore_cache");
    let url = "https://config.example/source.json";
    let runtime_path = dir.join("config.json");
    let raw = r#"{"outbounds":[{"tag":"v1","type":"direct"}]}"#;

    let engine = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        ConditionalMockFetcher::with_responses(vec![
            Ok(modified(raw, Some("\"e1\""), None)),
            Ok(modified(raw, Some("\"e1\""), None)),
        ]),
        crate::config::validator::NoopValidator,
    );
    engine.prepare_initial_detailed().await.unwrap();
    fs::remove_file(engine.cache_path()).unwrap();

    let res = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(res.status, RefreshStatus::Unchanged, "{res:?}");
    assert!(engine.cache_path().exists());
    assert_eq!(
        read_source_cache(engine.cache_path()).unwrap()["outbounds"][0]["tag"],
        "v1"
    );

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_cache_write_failure_does_not_advance_meta() {
    let dir = temp_test_dir("cache_write_fail");
    let url = "https://config.example/source.json";
    let runtime_path = dir.join("config.json");
    let v1 = r#"{"outbounds":[{"tag":"v1","type":"direct"}]}"#;
    let v2 = r#"{"outbounds":[{"tag":"v2","type":"direct"}]}"#;

    let engine = RuntimeConfigEngine::new(
        SourceLocator::parse(url).unwrap(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        ConditionalMockFetcher::with_responses(vec![
            Ok(modified(v1, Some("\"e1\""), None)),
            Ok(modified(v2, Some("\"e2\""), None)),
        ]),
        crate::config::validator::NoopValidator,
    );
    engine.prepare_initial_detailed().await.unwrap();

    // Replace source-cache.json with a directory so atomic rename onto it fails.
    fs::remove_file(engine.cache_path()).unwrap();
    fs::create_dir(engine.cache_path()).unwrap();

    let res = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(res.status, RefreshStatus::Applied, "{res:?}");
    assert_eq!(
        read_source_cache_meta(engine.meta_path())
            .unwrap()
            .validators
            .etag
            .as_deref(),
        Some("\"e1\"")
    );

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_refresh_keeps_current_on_check_failure() {
    let dir = temp_test_dir("refresh_fail");
    let url = "https://config.example/source.json";
    let initial_payload = r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"old","type":"direct"}]}"#;
    let updated_payload = r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"new","type":"direct"}]}"#;

    let fetcher = FakeFetcher {
        responses: HashMap::from([(url.to_string(), Ok(initial_payload.to_string()))]),
    };
    let runtime_path = dir.join("config.json");
    let locator = SourceLocator::parse(url).unwrap();

    let engine = RuntimeConfigEngine::new(
        locator.clone(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher,
        crate::config::validator::NoopValidator,
    );
    engine.prepare_initial().await.unwrap();

    let fetcher_updated = FakeFetcher {
        responses: HashMap::from([(url.to_string(), Ok(updated_payload.to_string()))]),
    };
    let engine_refresh = RuntimeConfigEngine::new(
        locator,
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher_updated,
        |_: &Path| Err(CantoError::Config("invalid new config".to_string())),
    );

    let outcome = engine_refresh.refresh().await.unwrap();
    assert!(matches!(outcome, RefreshOutcome::KeepCurrent));

    let current: Value = serde_json::from_str(&fs::read_to_string(&runtime_path).unwrap()).unwrap();
    assert_eq!(current["outbounds"][0]["tag"], "old");

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_refresh_applies_and_updates_cache_when_valid() {
    let dir = temp_test_dir("refresh_ok");
    let url = "https://config.example/source.json";
    let initial_payload = r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"v1","type":"direct"}]}"#;
    let updated_payload = r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"v2","type":"direct"}]}"#;

    let fetcher = FakeFetcher {
        responses: HashMap::from([(url.to_string(), Ok(initial_payload.to_string()))]),
    };
    let runtime_path = dir.join("config.json");
    let locator = SourceLocator::parse(url).unwrap();

    let engine = RuntimeConfigEngine::new(
        locator.clone(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher,
        crate::config::validator::NoopValidator,
    );
    engine.prepare_initial().await.unwrap();

    let fetcher_updated = FakeFetcher {
        responses: HashMap::from([(url.to_string(), Ok(updated_payload.to_string()))]),
    };
    let engine_refresh = RuntimeConfigEngine::new(
        locator,
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher_updated,
        crate::config::validator::NoopValidator,
    );

    let outcome = engine_refresh.refresh().await.unwrap();
    let RefreshOutcome::Apply { overlayed, .. } = outcome else {
        panic!("expected Apply");
    };
    assert_eq!(overlayed["outbounds"][0]["tag"], "v2");

    let current: Value = serde_json::from_str(&fs::read_to_string(&runtime_path).unwrap()).unwrap();
    assert_eq!(current["outbounds"][0]["tag"], "v2");

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_refresh_with_keeps_current_and_cleans_staging_on_pre_commit_error() {
    let dir = temp_test_dir("pre_commit_fail");
    let url = "https://config.example/source.json";
    let initial_payload = r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"v1","type":"direct"}]}"#;
    let updated_payload = r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"v2","type":"direct"}],"experimental":{"clash_api":{"external_controller":"0.0.0.0:9091"}}}"#;

    let fetcher = FakeFetcher {
        responses: HashMap::from([(url.to_string(), Ok(initial_payload.to_string()))]),
    };
    let runtime_path = dir.join("config.json");
    let locator = SourceLocator::parse(url).unwrap();

    let engine = RuntimeConfigEngine::new(
        locator.clone(),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher,
        crate::config::validator::NoopValidator,
    );
    engine.prepare_initial().await.unwrap();

    let fetcher_updated = FakeFetcher {
        responses: HashMap::from([(url.to_string(), Ok(updated_payload.to_string()))]),
    };
    let engine_refresh = RuntimeConfigEngine::new(
        locator,
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        fetcher_updated,
        crate::config::validator::NoopValidator,
    );

    let outcome = engine_refresh
        .refresh_with(|hints| {
            assert_eq!(hints.clash_api_port, Some(9091));
            Err(CantoError::Network("nft transaction failed".to_string()))
        })
        .await
        .unwrap();
    assert!(matches!(outcome, RefreshOutcome::KeepCurrent));
    assert!(!dir.join("config.json.next").exists());

    let current: Value = serde_json::from_str(&fs::read_to_string(&runtime_path).unwrap()).unwrap();
    assert_eq!(current["outbounds"][0]["tag"], "v1");

    let cached: Value =
        serde_json::from_str(&fs::read_to_string(engine_refresh.cache_path()).unwrap()).unwrap();
    assert_eq!(cached["outbounds"][0]["tag"], "v1");

    fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn test_refresh_local_file_source_applies_skips_and_preserves_on_error() {
    let dir = temp_test_dir("file_refresh");
    let source_path = dir.join("source.json");
    let runtime_path = dir.join("config.json");
    fs::write(
        &source_path,
        r#"{"outbounds":[{"tag":"local-v1","type":"direct"}]}"#,
    )
    .unwrap();

    let engine = RuntimeConfigEngine::new(
        SourceLocator::File(source_path.clone()),
        NetworkSettings::default(),
        dir.clone(),
        runtime_path.clone(),
        FakeFetcher {
            responses: HashMap::new(),
        },
        crate::config::validator::NoopValidator,
    );

    let init = engine.prepare_initial_detailed().await.unwrap();
    assert_eq!(init.load_source, StartupLoadSource::File);
    assert!(!engine.cache_path().exists());
    assert!(!engine.meta_path().exists());

    let unchanged = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(unchanged.status, RefreshStatus::Unchanged, "{unchanged:?}");

    fs::write(
        &source_path,
        r#"{"outbounds":[{"tag":"local-v2","type":"direct"}]}"#,
    )
    .unwrap();
    let applied = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(applied.status, RefreshStatus::Applied, "{applied:?}");
    assert!(!engine.cache_path().exists());
    assert!(!engine.meta_path().exists());
    let current: Value = serde_json::from_str(&fs::read_to_string(&runtime_path).unwrap()).unwrap();
    assert_eq!(current["outbounds"][0]["tag"], "local-v2");

    fs::write(&source_path, "{broken json").unwrap();
    let failed = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(failed.status, RefreshStatus::Failed, "{failed:?}");
    let still_v2: Value =
        serde_json::from_str(&fs::read_to_string(&runtime_path).unwrap()).unwrap();
    assert_eq!(still_v2["outbounds"][0]["tag"], "local-v2");

    fs::remove_dir_all(&dir).ok();
}
