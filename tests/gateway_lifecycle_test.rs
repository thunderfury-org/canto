#![cfg(unix)]

use axum::Router;
use axum::extract::Path as AxumPath;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use canto::CantoError;
use canto::config::{GatewayConfig, load_gateway_config, save_gateway_config};
use canto::control::{
    BoundControlSocket, ConfigChangeTier, ControlClient, GatewayLifecycleState,
    classify_config_change, control_socket_path,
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
use std::time::Duration;
use tar::{Builder, EntryType, Header};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let idx = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "canto_gw_lc_{name}_{}_{}_{}",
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

fn script_healthy(ver: &str) -> String {
    format!(
        r#"#!/bin/sh
case "$1" in
  version) echo "sing-box version {ver}"; exit 0 ;;
  check)
    if grep -q '"INVALID_MARKER"' "$3" 2>/dev/null; then
      echo "bad config" >&2
      exit 1
    fi
    exit 0 ;;
  run) trap 'exit 0' TERM INT; while true; do sleep 1; done ;;
  *) exit 0 ;;
esac
"#
    )
}

fn script_crash_on_run(ver: &str) -> String {
    format!(
        r#"#!/bin/sh
case "$1" in
  version) echo "sing-box version {ver}"; exit 0 ;;
  check) exit 0 ;;
  run) exit 42 ;;
  *) exit 0 ;;
esac
"#
    )
}

fn script_crash_after_delay(ver: &str, delay_secs: &str) -> String {
    format!(
        r#"#!/bin/sh
case "$1" in
  version) echo "sing-box version {ver}"; exit 0 ;;
  check) exit 0 ;;
  run) sleep {delay_secs}; exit 42 ;;
  *) exit 0 ;;
esac
"#
    )
}

fn write_binary(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn write_minimal_source(path: &Path, marker: &str) {
    let src = json!({
        "log": { "level": "info", "marker": marker },
        "dns": { "servers": [{ "tag": "local", "type": "udp", "server": "223.5.5.5" }], "rules": [] },
        "outbounds": [{ "type": "direct", "tag": "direct" }],
        "route": { "final": "direct", "rules": [{ "action": "sniff" }] }
    });
    fs::write(path, serde_json::to_string_pretty(&src).unwrap()).unwrap();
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

async fn start_mock_release_server(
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

#[test]
fn test_classify_config_change_tiers() {
    let dir = temp_dir("tiers");
    let base = GatewayConfig::default_for_work_dir(&dir);

    let mut tier0 = base.clone();
    tier0.startup_delay_secs = 45;
    assert_eq!(
        classify_config_change(&base, &tier0),
        ConfigChangeTier::Tier0Metadata
    );
    tier0.clash_api_ui_url = Some("http://192.168.1.1:9090/ui".to_string());
    tier0.singbox.refresh_interval_secs = 3600;
    tier0.network.cn_ip_refresh_interval_secs = 86400;
    tier0.singbox.update.keep_backup = true;
    assert_eq!(
        classify_config_change(&base, &tier0),
        ConfigChangeTier::Tier0Metadata
    );

    let mut tier1 = base.clone();
    tier1.network.udp = true;
    tier1.network.bypass_cn = false;
    assert_eq!(
        classify_config_change(&base, &tier1),
        ConfigChangeTier::Tier1NetworkOnly
    );

    let mut tier1_ipv6 = base.clone();
    tier1_ipv6.network.ipv6 = canto::config::Ipv6Policy::Tproxy;
    assert_eq!(
        classify_config_change(&base, &tier1_ipv6),
        ConfigChangeTier::Tier1NetworkOnly
    );
    tier1_ipv6.network.ipv6 = canto::config::Ipv6Policy::Block;
    assert_eq!(
        classify_config_change(&base, &tier1_ipv6),
        ConfigChangeTier::Tier1NetworkOnly
    );

    let mut tier1_cn_v6 = base.clone();
    tier1_cn_v6.network.cn_ipv6_urls = vec!["https://example.com/cn_ipv6.txt".to_string()];
    assert_eq!(
        classify_config_change(&base, &tier1_cn_v6),
        ConfigChangeTier::Tier1NetworkOnly
    );

    let mut tier1_docker_v6 = base.clone();
    tier1_docker_v6.network.docker_ipv6_cidrs = vec!["fd00:d0c::/64".to_string()];
    assert_eq!(
        classify_config_change(&base, &tier1_docker_v6),
        ConfigChangeTier::Tier1NetworkOnly
    );

    let mut tier2 = base.clone();
    tier2.network.tproxy_port = 7999;
    assert_eq!(
        classify_config_change(&base, &tier2),
        ConfigChangeTier::Tier2RestartRequired
    );

    let mut tier2_src = base.clone();
    tier2_src.singbox.source = "/tmp/other.json".to_string();
    assert_eq!(
        classify_config_change(&base, &tier2_src),
        ConfigChangeTier::Tier2RestartRequired
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_standby_uninitialized_install_start_stop_restart_and_hot_apply_rollback() {
    let dir = temp_dir("full_flow");
    let source_ok = dir.join("source-ok.json");
    let source_bad = dir.join("source-bad.json");
    let crash_bin = dir.join("crash-sing-box");
    write_minimal_source(&source_ok, "OK_V1");
    write_minimal_source(&source_bad, "INVALID_MARKER");
    write_binary(&crash_bin, &script_crash_on_run("1.14.9"));

    let (mock_api, mock_srv) = start_mock_release_server("1.14.9", &script_healthy("1.14.9")).await;

    let sock = control_socket_path(&dir);
    let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
    let mut opts = GatewayRuntimeOptions::new(dir.clone(), true, true);
    opts.start_health_window = Duration::from_millis(250);
    opts.binary_switch_health_window = Duration::from_millis(250);

    let (runtime, handle) = GatewayRuntime::init(opts).unwrap();
    assert_eq!(
        handle.snapshot().lifecycle,
        GatewayLifecycleState::Uninitialized
    );

    let server = bound.into_server(handle.clone());
    let (ctrl_tx, ctrl_rx) = oneshot::channel::<()>();
    let ctrl_task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = ctrl_rx.await;
            })
            .await
    });
    let client = ControlClient::new(sock.clone());
    let test_body = async {
        // 1. Uninitialized standby keeps canto.sock online and refuses RestartSingBox.
        let st = client.status().await.unwrap();
        assert_eq!(st.lifecycle, GatewayLifecycleState::Uninitialized);
        assert!(!st.running);
        assert!(matches!(
            client.restart_sing_box().await,
            Err(CantoError::Conflict(_))
        ));

        // 2. Save initial config pointing to mock release API (binary not yet installed) -> Stopped.
        let mut cfg = GatewayConfig::default_for_work_dir(&dir);
        cfg.singbox.source = source_ok.to_string_lossy().to_string();
        cfg.singbox.update.api_base_url = Some(mock_api);
        let res = client.apply_gateway_config(cfg.clone()).await.unwrap();
        assert_eq!(res.lifecycle, GatewayLifecycleState::Stopped);
        assert!(!load_gateway_config(&dir).unwrap().unwrap().enabled);

        // 3. Standby install downloads, SHA256-verifies, checks version, and installs with zero child.
        let install_res = client.install_sing_box(None, false).await.unwrap();
        assert_eq!(install_res.lifecycle, GatewayLifecycleState::Stopped);
        assert!(!install_res.restarted_sing_box);
        assert!(dir.join("bin/sing-box").is_file());

        // 4. StartGateway -> persists enabled=true and enters Running.
        let start_res = client.start_gateway().await.unwrap();
        assert_eq!(start_res.lifecycle, GatewayLifecycleState::Running);
        let pid1 = start_res.sing_box_pid.unwrap();
        assert!(load_gateway_config(&dir).unwrap().unwrap().enabled);

        // 5. RestartSingBox spawns a new child PID.
        let restart_res = client.restart_sing_box().await.unwrap();
        assert_eq!(restart_res.lifecycle, GatewayLifecycleState::Running);
        assert!(restart_res.restarted_sing_box);
        let pid2 = restart_res.sing_box_pid.unwrap();
        assert_ne!(pid1, pid2);

        // 6. Tier-0 metadata change updates gateway.json & snapshot WITHOUT restarting sing-box.
        let mut tier0 = cfg.clone();
        tier0.enabled = true;
        tier0.clash_api_ui_url = Some("http://192.168.1.1:9090/ui".to_string());
        tier0.singbox.refresh_interval_secs = 7200;
        let tier0_res = client.apply_gateway_config(tier0.clone()).await.unwrap();
        assert_eq!(tier0_res.config_tier, Some(ConfigChangeTier::Tier0Metadata));
        assert!(!tier0_res.restarted_sing_box);
        assert_eq!(tier0_res.sing_box_pid, Some(pid2));
        assert_eq!(
            client.status().await.unwrap().clash_api_ui_url.as_deref(),
            Some("http://192.168.1.1:9090/ui")
        );

        // 7. Staging check failure -> ZERO write to config.json and gateway.json; child untouched.
        let before_runtime = fs::read_to_string(&cfg.singbox.config_path).unwrap();
        let before_gw = fs::read_to_string(canto::config::gateway_config_path(&dir)).unwrap();
        let mut bad_cfg = tier0.clone();
        bad_cfg.singbox.source = source_bad.to_string_lossy().to_string();
        assert!(client.apply_gateway_config(bad_cfg).await.is_err());
        assert_eq!(
            fs::read_to_string(&cfg.singbox.config_path).unwrap(),
            before_runtime
        );
        assert_eq!(
            fs::read_to_string(canto::config::gateway_config_path(&dir)).unwrap(),
            before_gw
        );
        assert_eq!(client.status().await.unwrap().sing_box_pid, Some(pid2));

        // 8. Tier-2 crash during health window -> rolls back config.json, gateway.json, and child!
        let mut crash_cfg = tier0.clone();
        crash_cfg.singbox.binary = crash_bin;
        let rollback_err = client
            .apply_gateway_config(crash_cfg)
            .await
            .unwrap_err()
            .to_string();
        assert!(rollback_err.contains("rolled back"), "{rollback_err}");
        assert_eq!(
            fs::read_to_string(canto::config::gateway_config_path(&dir)).unwrap(),
            before_gw
        );
        assert_eq!(
            client.status().await.unwrap().lifecycle,
            GatewayLifecycleState::Running
        );
        assert!(client.status().await.unwrap().sing_box_pid.is_some());

        // 9. StopGateway persists enabled=false and transitions to Stopped.
        let stop_res = client.stop_gateway().await.unwrap();
        assert_eq!(stop_res.lifecycle, GatewayLifecycleState::Stopped);
        assert!(stop_res.sing_box_pid.is_none());
        assert!(!load_gateway_config(&dir).unwrap().unwrap().enabled);
    };

    tokio::select! {
        _ = test_body => {}
        res = runtime.run() => {
            panic!("runtime exited unexpectedly: {res:?}");
        }
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    mock_srv.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_boot_error_with_missing_binary_stays_online_and_conflict_guard() {
    let dir = temp_dir("boot_error");
    let source_ok = dir.join("source-ok.json");
    write_minimal_source(&source_ok, "OK");

    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.binary = dir.join("does-not-exist-sing-box");
    cfg.singbox.source = source_ok.to_string_lossy().to_string();
    save_gateway_config(&dir, &cfg).unwrap();

    let sock = control_socket_path(&dir);
    let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
    let opts = GatewayRuntimeOptions::new(dir.clone(), true, true);
    let (runtime, handle) = GatewayRuntime::init(opts).unwrap();
    let server = bound.into_server(handle.clone());
    let (ctrl_tx, ctrl_rx) = oneshot::channel::<()>();
    let ctrl_task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = ctrl_rx.await;
            })
            .await
    });
    let client = ControlClient::new(sock);
    let test_body = async {
        let mut observed_error = false;
        for _ in 0..20 {
            let st = client.status().await.unwrap();
            if st.lifecycle == GatewayLifecycleState::Error && st.last_error.is_some() {
                observed_error = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            observed_error,
            "expected gateway to stay online in Error state"
        );

        // Runtime-only operations return Conflict when gateway is in Error standby.
        assert!(matches!(
            client.refresh_source(false).await,
            Err(CantoError::Conflict(_))
        ));
        assert!(matches!(
            client.update_sing_box(None, false).await,
            Err(CantoError::Conflict(_))
        ));
    };

    tokio::select! {
        _ = test_body => {}
        res = runtime.run() => {
            panic!("runtime exited unexpectedly: {res:?}");
        }
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_start_publishes_observability_before_health_window_and_resets_on_failure() {
    let dir = temp_dir("health_window_publish");
    let source_ok = dir.join("source-ok.json");
    let healthy_bin = dir.join("healthy-sing-box");
    let delayed_crash_bin = dir.join("delayed-crash-sing-box");
    write_minimal_source(&source_ok, "OK");
    write_binary(&healthy_bin, &script_healthy("1.14.9"));
    write_binary(
        &delayed_crash_bin,
        &script_crash_after_delay("1.14.9", "0.4"),
    );

    let configured_urls = vec!["https://example.invalid/cn.txt".to_string()];
    let mut initial_cfg = GatewayConfig::default_for_work_dir(&dir);
    initial_cfg.enabled = false;
    initial_cfg.singbox.binary = delayed_crash_bin.clone();
    initial_cfg.singbox.source = source_ok.to_string_lossy().to_string();
    initial_cfg.network.bypass_cn = true;
    save_gateway_config(&dir, &initial_cfg).unwrap();

    let sock = control_socket_path(&dir);
    let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
    let mut opts = GatewayRuntimeOptions::new(dir.clone(), true, true);
    opts.start_health_window = Duration::from_secs(2);

    let (runtime, handle) = GatewayRuntime::init(opts).unwrap();
    let server = bound.into_server(handle.clone());
    let (ctrl_tx, ctrl_rx) = oneshot::channel::<()>();
    let ctrl_task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = ctrl_rx.await;
            })
            .await
    });
    let client = ControlClient::new(sock);

    let test_body = async {
        // Update gateway.json directly so standby observability still holds stale empty cn_ip_urls.
        let mut crash_cfg = initial_cfg.clone();
        crash_cfg.network.cn_ip_urls = configured_urls.clone();
        save_gateway_config(&dir, &crash_cfg).unwrap();

        let start_client = client.clone();
        let start_task = tokio::spawn(async move { start_client.start_gateway().await });

        let mut observed_live = false;
        for _ in 0..40 {
            let st = client.status().await.unwrap();
            if st.sing_box_pid.is_some() {
                assert_eq!(st.lifecycle, GatewayLifecycleState::Running);
                assert!(st.running);
                assert_eq!(st.cn_ip.configured_sources, configured_urls);
                assert_eq!(
                    st.cn_ip.last_reason.as_deref(),
                    Some("network capture disabled (--no-network)")
                );
                assert!(!start_task.is_finished());
                observed_live = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            observed_live,
            "expected Running status and cn_ip snapshot before health window completed"
        );

        let err = start_task.await.unwrap().unwrap_err();
        assert!(err.to_string().contains("health window"), "{err}");

        let failed_st = client.status().await.unwrap();
        assert_eq!(failed_st.lifecycle, GatewayLifecycleState::Error);
        assert!(!failed_st.running);
        assert!(failed_st.last_error.is_some());
        assert_eq!(failed_st.sing_box_pid, None);
        assert!(!failed_st.network_capture_active);
        assert_eq!(
            failed_st.cn_ip.last_reason.as_deref(),
            Some("gateway is not running")
        );
        assert!(!load_gateway_config(&dir).unwrap().unwrap().enabled);

        // Now start with a healthy binary and verify live status during and after the health window.
        let mut ok_cfg = crash_cfg;
        ok_cfg.singbox.binary = healthy_bin;
        save_gateway_config(&dir, &ok_cfg).unwrap();

        let start_client = client.clone();
        let start_task = tokio::spawn(async move { start_client.start_gateway().await });

        let mut live_pid = None;
        for _ in 0..40 {
            let st = client.status().await.unwrap();
            if let Some(pid) = st.sing_box_pid {
                assert_eq!(st.lifecycle, GatewayLifecycleState::Running);
                assert!(st.running);
                assert_eq!(st.cn_ip.configured_sources, configured_urls);
                assert_eq!(
                    st.cn_ip.last_reason.as_deref(),
                    Some("network capture disabled (--no-network)")
                );
                live_pid = Some(pid);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let live_pid = live_pid.expect("expected live sing_box_pid during health window");

        let ok_res = start_task.await.unwrap().unwrap();
        assert_eq!(ok_res.lifecycle, GatewayLifecycleState::Running);
        assert_eq!(ok_res.sing_box_pid, Some(live_pid));
        assert!(load_gateway_config(&dir).unwrap().unwrap().enabled);

        let _ = client.stop_gateway().await.unwrap();
    };

    tokio::select! {
        _ = test_body => {}
        res = runtime.run() => {
            panic!("runtime exited unexpectedly: {res:?}");
        }
    }

    let _ = ctrl_tx.send(());
    let _ = ctrl_task.await;
    let _ = fs::remove_dir_all(&dir);
}
