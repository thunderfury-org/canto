use axum::http::StatusCode;
use canto::config::WebSettings;
use canto::config::{
    HttpFetcher, NetworkSettings, NoopValidator, RefreshOutcome, RefreshStatus,
    RuntimeConfigEngine, SourceLocator, read_source_cache_meta,
};
use canto::supervisor::ProcessSupervisor;
use canto::web::WebServer;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::oneshot;

const ADMIN_TOKEN: &str = "test_secret_token";

struct StudioServer {
    addr: SocketAddr,
    work_dir: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<canto::error::Result<()>>>,
    http: reqwest::Client,
}

impl StudioServer {
    async fn start() -> Self {
        let work_dir = temp_work_dir();
        let settings = WebSettings {
            enabled: true,
            listen: "127.0.0.1:0".to_string(),
            admin_token: ADMIN_TOKEN.to_string(),
            public_url: None,
            ..WebSettings::default()
        };
        let server = WebServer::new(settings, work_dir.clone());
        let bound = server.bind().await.expect("bind web studio");
        let addr = bound.local_addr();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            bound
                .run_with_signal(async {
                    let _ = shutdown_rx.await;
                })
                .await
        });

        let http = reqwest::Client::new();
        wait_for_http(&http, &format!("http://{addr}/")).await;

        Self {
            addr,
            work_dir,
            shutdown: Some(shutdown_tx),
            task: Some(task),
            http,
        }
    }

    fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    async fn json(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base()))
            .header("Authorization", format!("Bearer {ADMIN_TOKEN}"));
        if let Some(body) = body {
            req = req
                .header("Content-Type", "application/json")
                .body(body.to_string());
        }
        let response = req.send().await.expect("studio request");
        let status = StatusCode::from_u16(response.status().as_u16()).unwrap();
        let bytes = response.bytes().await.unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, value)
    }

    async fn seed_profile(&self) -> (String, String) {
        let template_body = json!({
            "name": "网关模板",
            "content": {
                "log": { "level": "warn" },
                "inbounds": [{ "type": "tun", "tag": "tun-in" }],
                "policy_groups": [
                    { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] },
                    { "type": "direct", "tag": "直连" }
                ],
                "node_groups": [
                    { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)(港|hk)}"] }
                ]
            }
        });
        let (status, template) = self
            .json(reqwest::Method::POST, "/api/templates", Some(template_body))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{template}");
        let template_id = template["id"].as_str().unwrap().to_string();

        let source_body = json!({
            "name": "自建节点",
            "type": "manual",
            "nodes": [
                { "type": "vless", "tag": "HK-01", "server": "hk.example.com", "server_port": 443 }
            ]
        });
        let (status, source) = self
            .json(reqwest::Method::POST, "/api/sources", Some(source_body))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{source}");
        let source_id = source["id"].as_str().unwrap().to_string();

        let profile_body = json!({
            "name": "家庭网关",
            "templateId": template_id,
            "sourceIds": [source_id]
        });
        let (status, profile) = self
            .json(reqwest::Method::POST, "/api/profiles", Some(profile_body))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{profile}");
        let token = profile["token"].as_str().unwrap().to_string();
        (source_id, token)
    }
}

impl Drop for StudioServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
        let _ = std::fs::remove_dir_all(&self.work_dir);
    }
}

async fn wait_for_http(client: &reqwest::Client, url: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        if client.get(url).send().await.is_ok() {
            return;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("web studio did not become ready at {url}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

static DIR_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn temp_work_dir() -> PathBuf {
    let count = DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "canto_loop_{}_{}_{}",
        std::process::id(),
        count,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn gateway_network() -> NetworkSettings {
    NetworkSettings {
        bypass_cn: false,
        ..NetworkSettings::default()
    }
}

#[tokio::test]
async fn test_gateway_fetches_studio_source_and_overlays_tproxy() {
    let studio = StudioServer::start().await;
    let (_source_id, token) = studio.seed_profile().await;
    let url = format!("{}/sub/{token}", studio.base());
    let locator = SourceLocator::parse(&url).unwrap();
    let runtime_path = studio.work_dir.join("config.json");

    let engine = RuntimeConfigEngine::new(
        locator,
        gateway_network(),
        studio.work_dir.clone(),
        runtime_path.clone(),
        HttpFetcher::default(),
        NoopValidator,
    );

    engine
        .prepare_initial()
        .await
        .expect("prepare studio config");

    let overlayed: Value =
        serde_json::from_str(&std::fs::read_to_string(&runtime_path).unwrap()).unwrap();
    assert_eq!(overlayed["inbounds"][0]["tag"], "mixed-in");
    assert_eq!(overlayed["inbounds"][1]["tag"], "tproxy-in");
    assert_eq!(overlayed["inbounds"][2]["tag"], "dns-in");
    assert_eq!(overlayed["outbounds"][3]["tag"], "HK-01");
    assert_eq!(overlayed["route"]["auto_detect_interface"], false);

    let supervisor = ProcessSupervisor::new(
        PathBuf::from("sing-box"),
        runtime_path.clone(),
        studio.work_dir.clone(),
    );
    if cfg!(target_os = "linux") && supervisor.verify_binary().is_ok() {
        supervisor
            .check_config(Some(&runtime_path))
            .expect("studio overlay should pass sing-box check");
    }
}

#[tokio::test]
async fn test_gateway_refresh_applies_studio_updates_and_skips_unchanged() {
    let studio = StudioServer::start().await;
    let (source_id, token) = studio.seed_profile().await;
    let url = format!("{}/sub/{token}", studio.base());
    let locator = SourceLocator::parse(&url).unwrap();
    let runtime_path = studio.work_dir.join("config.json");

    let engine = RuntimeConfigEngine::new(
        locator,
        gateway_network(),
        studio.work_dir.clone(),
        runtime_path.clone(),
        HttpFetcher::default(),
        NoopValidator,
    );

    engine.prepare_initial().await.unwrap();
    let initial_meta = read_source_cache_meta(engine.meta_path()).expect("meta written on init");
    assert!(
        initial_meta.validators.etag.is_some(),
        "studio should return ETag"
    );

    let not_mod = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(
        not_mod.status,
        RefreshStatus::NotModified,
        "identical studio source should return HTTP 304 Not Modified"
    );

    let forced_unchanged = engine.refresh_detailed(true, |_| Ok(())).await;
    assert_eq!(
        forced_unchanged.status,
        RefreshStatus::Unchanged,
        "forced fetch of identical studio source should skip restart"
    );

    let update = json!({
        "nodes": [
            { "type": "vless", "tag": "HK-01", "server": "hk.example.com", "server_port": 443 },
            { "type": "trojan", "tag": "HK-02", "server": "hk2.example.com", "server_port": 443 }
        ]
    });
    let (status, updated) = studio
        .json(
            reqwest::Method::PUT,
            &format!("/api/sources/{source_id}"),
            Some(update),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["nodeCount"], 2);

    let applied = engine.refresh_detailed(false, |_| Ok(())).await;
    assert_eq!(
        applied.status,
        RefreshStatus::Applied,
        "expected Applied after studio published new nodes"
    );
    let next = applied.applied_overlay.expect("applied overlay");
    let tags: Vec<&str> = next["outbounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["tag"].as_str().unwrap())
        .collect();
    assert!(tags.contains(&"HK-01"), "{tags:?}");
    assert!(tags.contains(&"HK-02"), "{tags:?}");
    let next_meta = read_source_cache_meta(engine.meta_path()).expect("meta refreshed");
    assert_ne!(next_meta.validators.etag, initial_meta.validators.etag);
}

#[tokio::test]
async fn test_gateway_refresh_keeps_current_for_invalid_profile_token() {
    let studio = StudioServer::start().await;
    let (_source_id, token) = studio.seed_profile().await;
    let good_url = format!("{}/sub/{token}", studio.base());
    let bad_url = format!("{}/sub/tok_does_not_exist", studio.base());
    let runtime_path = studio.work_dir.join("config.json");

    let engine_good = RuntimeConfigEngine::new(
        SourceLocator::parse(&good_url).unwrap(),
        gateway_network(),
        studio.work_dir.clone(),
        runtime_path.clone(),
        HttpFetcher::default(),
        NoopValidator,
    );
    engine_good.prepare_initial().await.unwrap();
    let engine_bad = RuntimeConfigEngine::new(
        SourceLocator::parse(&bad_url).unwrap(),
        gateway_network(),
        studio.work_dir.clone(),
        runtime_path.clone(),
        HttpFetcher::default(),
        |_: &std::path::Path| panic!("check should not run for invalid token"),
    );

    let outcome = engine_bad.refresh().await.unwrap();
    assert!(matches!(outcome, RefreshOutcome::KeepCurrent));

    let fallback = engine_bad.obtain_raw_source().await.unwrap();
    assert_eq!(fallback["outbounds"][3]["tag"], "HK-01");
}
