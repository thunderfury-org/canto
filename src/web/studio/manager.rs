use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tracing::{debug, warn};

use crate::error::Result;
use crate::web::studio::model::{NodeSource, SourceKind, now_unix_secs};
use crate::web::studio::parser::parse_subscription;
use crate::web::studio::store::SourceStore;

const MAX_SUBSCRIPTION_BYTES: usize = 10 * 1024 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 30;
const DEFAULT_ERROR_COOLDOWN_SECS: u64 = 5 * 60;

type RefreshOutcome = std::result::Result<Option<NodeSource>, String>;

#[derive(Debug, Clone)]
struct InflightRefresh {
    generation: u64,
    url: String,
    rx: watch::Receiver<Option<RefreshOutcome>>,
}

struct InflightCleanup {
    source_id: String,
    generation: u64,
    inflight: Arc<Mutex<HashMap<String, InflightRefresh>>>,
    tx: watch::Sender<Option<RefreshOutcome>>,
    finished: bool,
}

impl Drop for InflightCleanup {
    fn drop(&mut self) {
        {
            let mut guard = self
                .inflight
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = guard.get(&self.source_id)
                && entry.generation == self.generation
            {
                guard.remove(&self.source_id);
            }
        }
        if !self.finished {
            let _ = self.tx.send(Some(Err(
                "refresh task exited before publishing result".to_string()
            )));
        }
    }
}

/// Deep module managing node source ingestion, subscription fetching,
/// dialect decoding, singleflight lazy refresh, and node state transitions.
#[derive(Debug, Clone)]
pub struct NodeSourceManager {
    store: Arc<SourceStore>,
    client: reqwest::Client,
    inflight: Arc<Mutex<HashMap<String, InflightRefresh>>>,
    cooldowns: Arc<Mutex<HashMap<String, Instant>>>,
    next_generation: Arc<AtomicU64>,
    error_cooldown: Duration,
}

impl NodeSourceManager {
    pub fn new(store: Arc<SourceStore>, client: reqwest::Client) -> Self {
        Self::with_cooldown(
            store,
            client,
            Duration::from_secs(DEFAULT_ERROR_COOLDOWN_SECS),
        )
    }

    pub fn with_cooldown(
        store: Arc<SourceStore>,
        client: reqwest::Client,
        error_cooldown: Duration,
    ) -> Self {
        Self {
            store,
            client,
            inflight: Arc::new(Mutex::new(HashMap::new())),
            cooldowns: Arc::new(Mutex::new(HashMap::new())),
            next_generation: Arc::new(AtomicU64::new(1)),
            error_cooldown,
        }
    }

    pub fn store(&self) -> &Arc<SourceStore> {
        &self.store
    }

    /// Ingests node definitions into a source.
    /// If Subscription kind, fetches and parses content from URL.
    /// If Manual kind with provided content string, parses it.
    pub async fn ingest(&self, source: &mut NodeSource) -> std::result::Result<(), String> {
        match source.kind {
            SourceKind::Subscription => {
                let Some(url) = source.url.clone() else {
                    return Err("subscription source requires a url".to_string());
                };
                if !is_http_url(&url) {
                    return Err("subscription url must start with http:// or https://".to_string());
                }
                self.fetch_and_apply_nodes(source, &url).await;
                Ok(())
            }
            SourceKind::Manual => {
                if let Some(content) = source.content.clone() {
                    match parse_subscription(&content) {
                        Ok(nodes) => {
                            source.mark_active(nodes);
                            Ok(())
                        }
                        Err(err) => Err(format!("failed to parse node definitions: {err}")),
                    }
                } else if !source.nodes.is_empty() {
                    source.mark_active(source.nodes.clone());
                    Ok(())
                } else {
                    Err("manual source requires content or nodes".to_string())
                }
            }
        }
    }

    /// Refreshes an existing source by ID (explicit manual refresh; bypasses cooldown).
    pub async fn refresh(&self, id: &str) -> Result<Option<NodeSource>> {
        let Some(source) = self.store.get(id).await else {
            return Ok(None);
        };

        match source.kind {
            SourceKind::Subscription => {
                let Some(url) = source.url.clone() else {
                    return self
                        .store
                        .apply_refresh_outcome(
                            id,
                            SourceKind::Subscription,
                            None,
                            Err("subscription source requires a url".to_string()),
                        )
                        .await;
                };
                match self.singleflight_subscription_refresh(id, &url).await {
                    Ok(saved) => Ok(saved),
                    Err(err) => Err(crate::error::CantoError::Web(err)),
                }
            }
            SourceKind::Manual => {
                let expected_content = source.content.clone();
                let outcome = if let Some(content) = expected_content.as_deref() {
                    parse_subscription(content)
                } else if source.nodes.is_empty() {
                    Err("manual source has no content to refresh".to_string())
                } else {
                    Ok(source.nodes.clone())
                };
                self.store
                    .apply_refresh_outcome(
                        id,
                        SourceKind::Manual,
                        expected_content.as_deref(),
                        outcome,
                    )
                    .await
            }
        }
    }

    /// Lazily refreshes stale subscription sources bound to a profile before compilation.
    /// Uses per-source singleflight deduplication, runs distinct sources concurrently,
    /// honors the error cooldown, and preserves last-good nodes on upstream failures.
    pub async fn ensure_fresh_sources(&self, source_ids: &[String], default_ttl_secs: u64) {
        let mut seen = HashSet::new();
        let mut tasks = JoinSet::new();
        for id in source_ids {
            if !seen.insert(id.clone()) {
                continue;
            }
            let manager = self.clone();
            let id = id.clone();
            tasks.spawn(async move {
                manager.refresh_if_stale(&id, default_ttl_secs).await;
            });
        }
        while let Some(res) = tasks.join_next().await {
            if let Err(err) = res {
                warn!("Lazy source refresh task failed to join: {err}");
            }
        }
    }

    async fn refresh_if_stale(&self, id: &str, default_ttl_secs: u64) {
        let Some(source) = self.store.get(id).await else {
            return;
        };
        if !source.is_refresh_due(default_ttl_secs, now_unix_secs()) {
            return;
        }
        if self.is_in_cooldown(id) {
            debug!(
                "Skipping lazy refresh for source '{}' (in error cooldown)",
                id
            );
            return;
        }
        let Some(url) = source.url.clone() else {
            return;
        };
        if !is_http_url(&url) {
            return;
        }

        if let Err(err) = self.singleflight_subscription_refresh(id, &url).await {
            warn!("Lazy refresh for source '{id}' failed: {err}");
        }
    }

    async fn singleflight_subscription_refresh(&self, id: &str, url: &str) -> RefreshOutcome {
        let mut rx = {
            let mut guard = self
                .inflight
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(existing) = guard.get(id)
                && existing.url == url
            {
                existing.rx.clone()
            } else {
                let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
                let (tx, rx) = watch::channel(None);
                guard.insert(
                    id.to_string(),
                    InflightRefresh {
                        generation,
                        url: url.to_string(),
                        rx: rx.clone(),
                    },
                );
                let manager = self.clone();
                let source_id = id.to_string();
                let url_owned = url.to_string();
                let inflight = Arc::clone(&self.inflight);
                tokio::spawn(async move {
                    let mut cleanup = InflightCleanup {
                        source_id: source_id.clone(),
                        generation,
                        inflight,
                        tx,
                        finished: false,
                    };
                    let outcome = manager
                        .execute_subscription_refresh(&source_id, &url_owned)
                        .await;
                    {
                        let mut guard = cleanup
                            .inflight
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if let Some(entry) = guard.get(&cleanup.source_id)
                            && entry.generation == cleanup.generation
                        {
                            guard.remove(&cleanup.source_id);
                        }
                    }
                    cleanup.finished = true;
                    let _ = cleanup.tx.send(Some(outcome));
                });
                rx
            }
        };

        loop {
            if let Some(result) = rx.borrow_and_update().clone() {
                return result;
            }
            if rx.changed().await.is_err() {
                return Err("refresh task terminated unexpectedly".to_string());
            }
        }
    }

    async fn execute_subscription_refresh(&self, id: &str, url: &str) -> RefreshOutcome {
        let parsed = match self.fetch_subscription(url).await {
            Ok(body) => match parse_subscription(&body) {
                Ok(nodes) => Ok(nodes),
                Err(err) => {
                    warn!("Failed to parse subscription from '{url}': {err}");
                    Err(err)
                }
            },
            Err(err) => {
                warn!("{err}");
                Err(err)
            }
        };

        let succeeded = parsed.is_ok();
        let persisted = self
            .store
            .apply_refresh_outcome(id, SourceKind::Subscription, Some(url), parsed)
            .await
            .map_err(|err| err.to_string());

        if persisted.is_ok() {
            if succeeded {
                self.clear_cooldown(id);
            } else {
                self.mark_cooldown(id);
            }
        }

        persisted
    }

    fn is_in_cooldown(&self, id: &str) -> bool {
        if self.error_cooldown.is_zero() {
            return false;
        }
        let mut guard = self
            .cooldowns
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(until) = guard.get(id).copied() else {
            return false;
        };
        if Instant::now() < until {
            true
        } else {
            guard.remove(id);
            false
        }
    }

    fn mark_cooldown(&self, id: &str) {
        if self.error_cooldown.is_zero() {
            return;
        }
        let mut guard = self
            .cooldowns
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.insert(id.to_string(), Instant::now() + self.error_cooldown);
    }

    pub fn clear_cooldown(&self, id: &str) {
        let mut guard = self
            .cooldowns
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(id);
    }

    async fn fetch_and_apply_nodes(&self, source: &mut NodeSource, url: &str) {
        match self.fetch_subscription(url).await {
            Ok(body) => match parse_subscription(&body) {
                Ok(nodes) => source.mark_active(nodes),
                Err(err) => {
                    warn!("Failed to parse subscription from '{url}': {err}");
                    source.mark_error(err);
                }
            },
            Err(err) => {
                warn!("{err}");
                source.mark_error(err);
            }
        }
    }

    pub async fn fetch_subscription(&self, url: &str) -> std::result::Result<String, String> {
        let response = self
            .client
            .get(url)
            .header(
                "User-Agent",
                format!("canto/{} (sing-box)", env!("CARGO_PKG_VERSION")),
            )
            .timeout(Duration::from_secs(DEFAULT_TIMEOUT_SECS))
            .send()
            .await
            .map_err(|err| format!("failed to fetch '{url}': {err}"))?;

        let status = response.status();
        if !status.is_success() {
            return Err(format!("failed to fetch '{url}': HTTP {status}"));
        }

        let bytes = response
            .bytes()
            .await
            .map_err(|err| format!("failed to read '{url}': {err}"))?;
        if bytes.len() > MAX_SUBSCRIPTION_BYTES {
            return Err(format!("subscription from '{url}' exceeds 10MB"));
        }
        String::from_utf8(bytes.to_vec())
            .map_err(|err| format!("subscription from '{url}' is not valid UTF-8: {err}"))
    }
}

pub fn is_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::studio::model::SourceStatus;
    use axum::Router;
    use axum::routing::get;
    use std::path::PathBuf;
    use tokio::net::TcpListener;

    fn temp_test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "canto_manager_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn test_ingest_manual_source_content() {
        let dir = temp_test_dir("manual_ok");
        let store = Arc::new(SourceStore::empty(&dir));
        let manager = NodeSourceManager::new(store, reqwest::Client::new());

        let mut source = NodeSource {
            id: "src_1".to_string(),
            name: "手动源".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: Some("vless://user@host.com:443#HK-Node".to_string()),
            status: SourceStatus::Idle,
            last_updated: None,
            last_error: None,
            node_count: 0,
            nodes: Vec::new(),
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };

        manager.ingest(&mut source).await.unwrap();
        assert_eq!(source.status, SourceStatus::Active, "{source:?}");
        assert_eq!(source.node_count, 1);
        assert_eq!(source.nodes[0]["tag"], "HK-Node");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn test_ingest_manual_source_invalid_content() {
        let dir = temp_test_dir("manual_err");
        let store = Arc::new(SourceStore::empty(&dir));
        let manager = NodeSourceManager::new(store, reqwest::Client::new());

        let mut source = NodeSource {
            id: "src_2".to_string(),
            name: "错误手动源".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: Some("not-valid-node".to_string()),
            status: SourceStatus::Idle,
            last_updated: None,
            last_error: None,
            node_count: 0,
            nodes: Vec::new(),
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };

        let err = manager.ingest(&mut source).await.unwrap_err();
        assert!(err.contains("failed to parse"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn test_ingest_subscription_requires_http_url() {
        let dir = temp_test_dir("sub_url_err");
        let store = Arc::new(SourceStore::empty(&dir));
        let manager = NodeSourceManager::new(store, reqwest::Client::new());

        let mut source = NodeSource {
            id: "src_3".to_string(),
            name: "非HTTP订阅".to_string(),
            kind: SourceKind::Subscription,
            url: Some("ftp://example.com/nodes".to_string()),
            content: None,
            status: SourceStatus::Idle,
            last_updated: None,
            last_error: None,
            node_count: 0,
            nodes: Vec::new(),
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };

        let err = manager.ingest(&mut source).await.unwrap_err();
        assert!(err.contains("http:// or https://"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn test_refresh_manual_source() {
        let dir = temp_test_dir("refresh_manual");
        let store = Arc::new(SourceStore::empty(&dir));
        let manager = NodeSourceManager::new(Arc::clone(&store), reqwest::Client::new());

        let source = NodeSource {
            id: "src_4".to_string(),
            name: "待刷新源".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: Some("trojan://pass@host.com:443#Trojan-Node".to_string()),
            status: SourceStatus::Idle,
            last_updated: None,
            last_error: None,
            node_count: 0,
            nodes: Vec::new(),
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };
        store.insert(source).await.unwrap();

        let updated = manager.refresh("src_4").await.unwrap().unwrap();
        assert_eq!(updated.status, SourceStatus::Active, "{updated:?}");
        assert_eq!(updated.node_count, 1);
        assert_eq!(updated.nodes[0]["tag"], "Trojan-Node");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn test_singleflight_coalesces_concurrent_lazy_refreshes_and_preserves_concurrent_edits()
    {
        let dir = temp_test_dir("singleflight");
        let store = Arc::new(SourceStore::empty(&dir));
        let manager = NodeSourceManager::new(Arc::clone(&store), reqwest::Client::new());

        let hits = Arc::new(AtomicU64::new(0));
        let hits_clone = Arc::clone(&hits);
        let app = Router::new().route(
            "/sub",
            get(move || {
                let hits = Arc::clone(&hits_clone);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    "vless://uuid@example.com:443#Fresh-HK"
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let source = NodeSource {
            id: "src_sf".to_string(),
            name: "Singleflight".to_string(),
            kind: SourceKind::Subscription,
            url: Some(format!("http://{addr}/sub")),
            content: None,
            status: SourceStatus::Active,
            last_updated: Some("2020-01-01T00:00:00Z".to_string()),
            last_error: None,
            node_count: 1,
            nodes: vec![serde_json::json!({"type":"vless","tag":"Old-HK"})],
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };
        store.insert(source).await.unwrap();

        // Fire 8 concurrent ensure_fresh_sources calls AND concurrently edit `prefix`
        let mut tasks = JoinSet::new();
        for _ in 0..8 {
            let mgr = manager.clone();
            tasks.spawn(async move {
                mgr.ensure_fresh_sources(&["src_sf".to_string()], 60).await;
            });
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
        let mut edited = store.get("src_sf").await.unwrap();
        edited.prefix = Some("[并发保留] ".to_string());
        store.replace(edited).await.unwrap();

        while let Some(res) = tasks.join_next().await {
            res.unwrap();
        }

        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let saved = store.get("src_sf").await.unwrap();
        assert_eq!(saved.status, SourceStatus::Active, "{saved:?}");
        assert_eq!(saved.nodes[0]["tag"], "Fresh-HK");
        assert_eq!(saved.prefix.as_deref(), Some("[并发保留] "));

        server.abort();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn test_lazy_refresh_cooldown_and_manual_bypass() {
        let dir = temp_test_dir("cooldown");
        let store = Arc::new(SourceStore::empty(&dir));
        let manager = NodeSourceManager::with_cooldown(
            Arc::clone(&store),
            reqwest::Client::new(),
            Duration::from_secs(300),
        );

        let hits = Arc::new(AtomicU64::new(0));
        let hits_clone = Arc::clone(&hits);
        let app = Router::new().route(
            "/flaky",
            get(move || {
                let hits = Arc::clone(&hits_clone);
                async move {
                    let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    if count == 1 {
                        (axum::http::StatusCode::BAD_GATEWAY, "upstream error")
                    } else {
                        (
                            axum::http::StatusCode::OK,
                            "vless://uuid@example.com:443#Recovered",
                        )
                    }
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let source = NodeSource {
            id: "src_cd".to_string(),
            name: "Cooldown".to_string(),
            kind: SourceKind::Subscription,
            url: Some(format!("http://{addr}/flaky")),
            content: None,
            status: SourceStatus::Active,
            last_updated: Some("2020-01-01T00:00:00Z".to_string()),
            last_error: None,
            node_count: 1,
            nodes: vec![serde_json::json!({"type":"vless","tag":"Last-Good"})],
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };
        store.insert(source).await.unwrap();

        // 1st lazy refresh fails -> preserves Last-Good and activates cooldown
        manager
            .ensure_fresh_sources(&["src_cd".to_string()], 60)
            .await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let after_err = store.get("src_cd").await.unwrap();
        assert_eq!(after_err.status, SourceStatus::Error, "{after_err:?}");
        assert_eq!(after_err.nodes[0]["tag"], "Last-Good");

        // 2nd lazy refresh hits cooldown -> does NOT hit upstream
        manager
            .ensure_fresh_sources(&["src_cd".to_string()], 60)
            .await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Manual refresh bypasses cooldown and recovers
        let recovered = manager.refresh("src_cd").await.unwrap().unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(recovered.status, SourceStatus::Active, "{recovered:?}");
        assert_eq!(recovered.nodes[0]["tag"], "Recovered");

        server.abort();
        std::fs::remove_dir_all(&dir).ok();
    }
}
