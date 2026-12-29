#![allow(dead_code)]

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use canto::config::{SourceLocator, StartupLoadSource, WebSettings};
use canto::control::{
    GatewayCommand, GatewayControlHandle, GatewayLifecycleState, InitialCnIpStatusConfig,
    InitialLifecycleConfig, InitialSingBoxStatusConfig, InitialStatusConfig,
};
use serde_json::{Value, json};
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "canto_gw_console_api_{name}_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn gateway_web_settings(admin_token: &str, studio: bool, gateway: bool) -> WebSettings {
    WebSettings {
        enabled: true,
        studio,
        gateway,
        wan_access: false,
        listen: "127.0.0.1:0".to_string(),
        admin_token: admin_token.to_string(),
        public_url: None,
        source_refresh_ttl_secs: 3600,
        admin_token_from_env: false,
    }
}

pub fn make_control(
    lifecycle: GatewayLifecycleState,
) -> (GatewayControlHandle, mpsc::Receiver<GatewayCommand>) {
    GatewayControlHandle::new_with_lifecycle(InitialLifecycleConfig {
        lifecycle,
        last_error: None,
        network_capture_active: lifecycle == GatewayLifecycleState::Running,
        clash_api_ui_url: Some("http://192.168.1.1:9090/ui".to_string()),
        status: InitialStatusConfig {
            locator: SourceLocator::parse("https://example.com/sub.json").unwrap(),
            startup_source: StartupLoadSource::File,
            startup_fallback_error: None,
            source_interval: Some(Duration::from_secs(3600)),
            cn_ip: InitialCnIpStatusConfig::disabled(Vec::new(), "not running"),
            sing_box: InitialSingBoxStatusConfig::default(),
        },
    })
}

pub async fn read_json(resp: axum::response::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let val = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({ "_raw": String::from_utf8_lossy(&bytes).to_string() }));
    (status, val)
}

pub fn req_with_peer(method: &str, uri: &str, peer: Option<&str>, body: Body) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    let mut req = builder.body(body).unwrap();
    if let Some(ip_str) = peer {
        let addr: SocketAddr = format!("{ip_str}:45678").parse().unwrap();
        req.extensions_mut().insert(ConnectInfo(addr));
    }
    req
}

#[cfg(unix)]
pub fn write_fake_sing_box(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-sing-box");
    fs::write(
        &path,
        "#!/bin/sh\nif [ \"$1\" = \"version\" ]; then echo 'sing-box version 1.14.0'; exit 0; fi\nif [ \"$1\" = \"check\" ]; then exit 0; fi\nexit 0\n",
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}
