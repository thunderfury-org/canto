#![allow(dead_code)]

use axum::Router;
use axum::extract::Path as AxumPath;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use canto::control::{
    BoundControlSocket, ControlClient, GatewayLifecycleState, GatewayStatusSnapshot, RecoveryMode,
    control_socket_path,
};
use canto::singbox::{SingBoxVersion, detect_asset_targets, encode_hex_lower, expected_asset_name};
use canto::supervisor::{GatewayRuntime, GatewayRuntimeOptions};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tar::{Builder, EntryType, Header};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn temp_dir(name: &str) -> PathBuf {
    let idx = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "canto_gw_rec_{name}_{}_{}_{}",
        std::process::id(),
        idx,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn write_binary(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content).unwrap();
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).unwrap();
    fs::rename(&tmp, path).unwrap();
}

pub fn script_healthy(ver: &str) -> String {
    format!(
        r#"#!/bin/sh
case "$1" in
  version) echo "sing-box version {ver}"; exit 0 ;;
  check) exit 0 ;;
  run) trap 'exit 0' TERM INT; while true; do sleep 1; done ;;
  *) exit 0 ;;
esac
"#
    )
}

pub fn script_crash_on_run(ver: &str, code: i32) -> String {
    format!(
        r#"#!/bin/sh
case "$1" in
  version) echo "sing-box version {ver}"; exit 0 ;;
  check) exit 0 ;;
  run) exit {code} ;;
  *) exit 0 ;;
esac
"#
    )
}

pub fn script_flag_controlled(ver: &str, exit_flag: &Path, exit_code: i32) -> String {
    format!(
        r#"#!/bin/sh
case "$1" in
  version) echo "sing-box version {ver}"; exit 0 ;;
  check) exit 0 ;;
  run)
    trap 'exit 0' TERM INT
    while true; do
      if [ -f "{flag}" ]; then
        exit {exit_code}
      fi
      sleep 0.05
    done
    ;;
  *) exit 0 ;;
esac
"#,
        flag = exit_flag.display()
    )
}

pub fn script_slow_check(ver: &str, sleep_secs: &str) -> String {
    format!(
        r#"#!/bin/sh
case "$1" in
  version) echo "sing-box version {ver}"; exit 0 ;;
  check) sleep {sleep_secs}; exit 0 ;;
  run) trap 'exit 0' TERM INT; while true; do sleep 1; done ;;
  *) exit 0 ;;
esac
"#
    )
}

pub fn write_minimal_source(path: &Path, marker: &str) {
    let src = json!({
        "log": { "level": "info", "marker": marker },
        "dns": { "servers": [{ "tag": "local", "type": "udp", "server": "223.5.5.5" }], "rules": [] },
        "outbounds": [{ "type": "direct", "tag": "direct" }],
        "route": { "final": "direct", "rules": [{ "action": "sniff" }] }
    });
    fs::write(path, serde_json::to_string_pretty(&src).unwrap()).unwrap();
}

pub fn fast_opts(dir: &Path, web_gateway_mode: bool) -> GatewayRuntimeOptions {
    let mut opts = GatewayRuntimeOptions::new(dir.to_path_buf(), web_gateway_mode, true);
    opts.start_health_window = Duration::from_millis(120);
    opts.binary_switch_health_window = Duration::from_millis(120);
    opts.recovery_backoff_steps = vec![
        Duration::from_millis(120),
        Duration::from_millis(240),
        Duration::from_millis(480),
    ];
    opts.recovery_stability_window = Duration::from_millis(500);
    opts
}

pub async fn spawn_control_server(
    dir: &Path,
    opts: GatewayRuntimeOptions,
) -> (
    GatewayRuntime,
    ControlClient,
    oneshot::Sender<()>,
    tokio::task::JoinHandle<canto::Result<()>>,
) {
    let sock = control_socket_path(dir);
    let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
    let (runtime, handle) = GatewayRuntime::init(opts).unwrap();
    let server = bound.into_server(handle);
    let (tx, rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = rx.await;
            })
            .await
    });
    (runtime, ControlClient::new(sock), tx, task)
}

pub async fn wait_status<F>(
    client: &ControlClient,
    timeout: Duration,
    mut pred: F,
) -> GatewayStatusSnapshot
where
    F: FnMut(&GatewayStatusSnapshot) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut last = None;
    loop {
        if let Ok(Some(snap)) = client.status_if_running().await {
            if pred(&snap) {
                return snap;
            }
            last = Some(snap);
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for gateway status; last snapshot: {last:?}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

pub async fn wait_running_settled(
    client: &ControlClient,
    timeout: Duration,
) -> GatewayStatusSnapshot {
    wait_status(client, timeout, |s| {
        s.lifecycle == GatewayLifecycleState::Running
            && s.sing_box_pid.is_some()
            && !s.recovery.in_flight
            && s.recovery.mode == RecoveryMode::Idle
    })
    .await
}

fn make_tar_gz(dir_name: &str, content: &str) -> (Vec<u8>, String) {
    let bytes = content.as_bytes();
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    {
        let mut builder = Builder::new(&mut encoder);
        let mut dir_hdr = Header::new_gnu();
        dir_hdr.set_entry_type(EntryType::Directory);
        dir_hdr.set_mode(0o755);
        dir_hdr.set_size(0);
        dir_hdr.set_cksum();
        builder
            .append_data(&mut dir_hdr, dir_name, io::empty())
            .unwrap();

        let mut bin_hdr = Header::new_gnu();
        bin_hdr.set_entry_type(EntryType::Regular);
        bin_hdr.set_mode(0o755);
        bin_hdr.set_size(bytes.len() as u64);
        bin_hdr.set_cksum();
        builder
            .append_data(&mut bin_hdr, format!("{dir_name}/sing-box"), bytes)
            .unwrap();
        builder.finish().unwrap();
    }
    let archive = encoder.finish().unwrap();
    let sha = encode_hex_lower(&Sha256::digest(&archive));
    (archive, sha)
}

pub async fn start_mock_release_server(
    version: &str,
    binary_script: &str,
) -> (String, tokio::task::JoinHandle<()>) {
    let target = detect_asset_targets(None)
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let parsed_ver = SingBoxVersion::parse(version).unwrap();
    let asset = expected_asset_name(&parsed_ver, &target);
    let stem = asset.strip_suffix(".tar.gz").unwrap().to_string();
    let (archive, sha) = make_tar_gz(&stem, binary_script);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let base_clone = base.clone();
    let ver = version.to_string();
    let asset_arc = Arc::new(asset);
    let archive_arc = Arc::new(archive);

    let app = Router::new()
        .route(
            "/repos/SagerNet/sing-box/releases",
            get({
                let asset = Arc::clone(&asset_arc);
                let ver = ver.clone();
                let base = base_clone.clone();
                move || {
                    let asset = Arc::clone(&asset);
                    let ver = ver.clone();
                    let base = base.clone();
                    async move {
                        let body = json!([{
                            "tag_name": format!("v{ver}"),
                            "prerelease": false,
                            "draft": false,
                            "assets": [{
                                "name": asset.as_str(),
                                "digest": format!("sha256:{sha}"),
                                "browser_download_url": format!("{base}/dl/{ver}/{}", asset.as_str())
                            }]
                        }]);
                        (StatusCode::OK, axum::Json(body))
                    }
                }
            }),
        )
        .route(
            "/dl/{ver}/{name}",
            get({
                let archive = Arc::clone(&archive_arc);
                let expected = Arc::clone(&asset_arc);
                move |AxumPath((_v, name)): AxumPath<(String, String)>| {
                    let archive = Arc::clone(&archive);
                    let expected = Arc::clone(&expected);
                    async move {
                        if name == *expected {
                            (StatusCode::OK, (*archive).clone()).into_response()
                        } else {
                            StatusCode::NOT_FOUND.into_response()
                        }
                    }
                }
            }),
        );

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (base, handle)
}
