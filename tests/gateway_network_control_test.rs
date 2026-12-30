#![cfg(unix)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use canto::config::{RefreshStatus, SourceLocator, StartupLoadSource, WebSettings};
use canto::control::{
    BoundControlSocket, ControlClient, GatewayCommand, GatewayControlHandle, GatewayLifecycleState,
    GatewayStatusSnapshot, InitialCnIpStatusConfig, InitialLifecycleConfig,
    InitialSingBoxStatusConfig, InitialStatusConfig, LogFilter, NetworkRefreshOutcomeRecord,
    NetworkRefreshTriggerResponse, RefreshTrigger, control_socket_path,
};
use canto::error::CantoError;
use canto::time::now_unix_secs;
use canto::web::{WebState, create_app};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::oneshot;
use tower::ServiceExt;

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let idx = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "canto_gw_net_{name}_{}_{}_{}",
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

fn make_handle(
    lifecycle: GatewayLifecycleState,
    capture_enabled: bool,
) -> (
    GatewayControlHandle,
    tokio::sync::mpsc::Receiver<GatewayCommand>,
) {
    let (handle, rx) = GatewayControlHandle::new_with_lifecycle(InitialLifecycleConfig {
        lifecycle,
        last_error: None,
        network_capture_active: capture_enabled,
        clash_api_ui_url: None,
        status: InitialStatusConfig {
            locator: SourceLocator::parse("/etc/canto/source.json").unwrap(),
            startup_source: StartupLoadSource::File,
            startup_fallback_error: None,
            source_interval: None,
            cn_ip: InitialCnIpStatusConfig::disabled(Vec::new(), "disabled"),
            sing_box: InitialSingBoxStatusConfig::default(),
        },
    });
    if capture_enabled {
        handle.set_network_capture_active(
            true,
            vec!["192.168.1.0/24".to_string()],
            vec!["fe80::/10".to_string(), "fc00::/7".to_string()],
            None,
        );
        handle.set_network_watcher_active(true);
    } else {
        handle.set_network_capture_active(
            false,
            Vec::new(),
            Vec::new(),
            Some("network.enabled is false".to_string()),
        );
    }
    (handle, rx)
}

#[tokio::test]
async fn test_network_refresh_single_flight_force_and_lifecycle_mutex() {
    let (handle, mut rx) = make_handle(GatewayLifecycleState::Running, true);

    let h1 = handle.clone();
    let h2 = handle.clone();
    let h_force = handle.clone();

    let t1 = tokio::spawn(async move { h1.refresh_network(false).await });
    let cmd1 = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("timed out waiting for first command")
        .expect("channel closed");
    let GatewayCommand::RefreshNetwork {
        force: force1,
        guard: guard1,
    } = cmd1
    else {
        panic!("expected RefreshNetwork");
    };
    assert!(!force1);
    assert!(handle.snapshot().network.in_flight);

    // Concurrent non-force request coalesces into the in-flight refresh.
    let t2 = tokio::spawn(async move { h2.refresh_network(false).await });
    // Concurrent --force request waits behind the in-flight non-force refresh.
    let t_force = tokio::spawn(async move { h_force.refresh_network(true).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(rx.try_recv().is_err(), "expected single-flight coalescing");

    // Lifecycle operation is mutually excluded while network_inflight is active.
    let conflict = handle.stop_gateway().await.unwrap_err();
    assert!(
        matches!(conflict, CantoError::Conflict(_)),
        "expected Conflict, got {conflict:?}"
    );

    guard1.complete(Ok(NetworkRefreshTriggerResponse {
        status: RefreshStatus::Unchanged,
        message: "unchanged".to_string(),
        updated_nft: false,
        policy_route_repaired: false,
        lan_ipv4_cidrs: vec!["192.168.1.0/24".to_string()],
        lan_ipv6_cidrs: vec!["fe80::/10".to_string(), "fc00::/7".to_string()],
    }));

    let res1 = t1.await.unwrap().unwrap();
    assert_eq!(res1.status, RefreshStatus::Unchanged, "{res1:?}");
    let res2 = t2.await.unwrap().unwrap();
    assert_eq!(res2.status, RefreshStatus::Unchanged, "{res2:?}");

    // Now the waiting --force request dispatches its own forced refresh.
    let cmd2 = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("timed out waiting for forced command")
        .expect("channel closed");
    let GatewayCommand::RefreshNetwork {
        force: force2,
        guard: guard2,
    } = cmd2
    else {
        panic!("expected forced RefreshNetwork");
    };
    assert!(force2);
    guard2.complete(Ok(NetworkRefreshTriggerResponse {
        status: RefreshStatus::Applied,
        message: "forced".to_string(),
        updated_nft: true,
        policy_route_repaired: true,
        lan_ipv4_cidrs: vec!["192.168.1.0/24".to_string()],
        lan_ipv6_cidrs: vec![
            "fe80::/10".to_string(),
            "fc00::/7".to_string(),
            "2408:826::/64".to_string(),
        ],
    }));

    let forced_res = t_force.await.unwrap().unwrap();
    assert_eq!(forced_res.status, RefreshStatus::Applied, "{forced_res:?}");
    assert!(forced_res.updated_nft);
    assert!(forced_res.policy_route_repaired);
    assert!(!handle.snapshot().network.in_flight);
}

#[tokio::test]
async fn test_network_log_ring_buffer_quiets_netlink_unchanged_only() {
    let (handle, _rx) = make_handle(GatewayLifecycleState::Running, true);
    let now = now_unix_secs();

    handle.record_network_outcome(
        RefreshTrigger::Netlink,
        &NetworkRefreshOutcomeRecord {
            status: RefreshStatus::Unchanged,
            reason: "routine netlink check".to_string(),
            updated_nft: false,
            policy_route_repaired: false,
            lan_ipv4_cidrs: vec!["192.168.1.0/24".to_string()],
            lan_ipv6_cidrs: vec!["fe80::/10".to_string(), "fc00::/7".to_string()],
        },
        now,
    );
    assert!(
        handle
            .log_buffer()
            .snapshot(&LogFilter::default())
            .is_empty(),
        "netlink unchanged should not spam LogRingBuffer"
    );
    assert_eq!(
        handle.snapshot().network.last_trigger,
        Some(RefreshTrigger::Netlink)
    );
    assert_eq!(
        handle.snapshot().network.last_outcome,
        Some(RefreshStatus::Unchanged)
    );

    handle.record_network_outcome(
        RefreshTrigger::Manual,
        &NetworkRefreshOutcomeRecord {
            status: RefreshStatus::Unchanged,
            reason: "manual check".to_string(),
            updated_nft: false,
            policy_route_repaired: false,
            lan_ipv4_cidrs: vec!["192.168.1.0/24".to_string()],
            lan_ipv6_cidrs: vec!["fe80::/10".to_string(), "fc00::/7".to_string()],
        },
        now,
    );
    handle.record_network_outcome(
        RefreshTrigger::Netlink,
        &NetworkRefreshOutcomeRecord {
            status: RefreshStatus::Applied,
            reason: "prefix rotated".to_string(),
            updated_nft: true,
            policy_route_repaired: false,
            lan_ipv4_cidrs: vec!["192.168.1.0/24".to_string()],
            lan_ipv6_cidrs: vec![
                "fe80::/10".to_string(),
                "fc00::/7".to_string(),
                "2408:826::/64".to_string(),
            ],
        },
        now,
    );
    handle.record_network_outcome(
        RefreshTrigger::Netlink,
        &NetworkRefreshOutcomeRecord {
            status: RefreshStatus::Failed,
            reason: "ip -6 route failed".to_string(),
            updated_nft: false,
            policy_route_repaired: false,
            lan_ipv4_cidrs: vec!["192.168.1.0/24".to_string()],
            lan_ipv6_cidrs: vec![
                "fe80::/10".to_string(),
                "fc00::/7".to_string(),
                "2408:826::/64".to_string(),
            ],
        },
        now,
    );

    let logs = handle.log_buffer().snapshot(&LogFilter::default());
    assert_eq!(logs.len(), 3);
    assert!(logs[0].message.contains("manual check"));
    assert!(logs[1].message.contains("prefix rotated"));
    assert!(logs[2].message.contains("ip -6 route failed"));
}

#[tokio::test]
async fn test_uds_and_http_network_refresh_contracts_and_states() {
    let dir = temp_dir("uds_http");
    let sock_path = control_socket_path(&dir);

    // 1. Stopped daemon -> UDS client fails cleanly.
    let client = ControlClient::new(sock_path.clone());
    assert!(
        client
            .refresh_network(false)
            .await
            .unwrap_err()
            .to_string()
            .contains("not running")
    );

    // 2. Running + capture enabled -> UDS round-trip succeeds.
    let (handle, mut rx) = make_handle(GatewayLifecycleState::Running, true);
    let server = BoundControlSocket::bind(sock_path.clone())
        .await
        .unwrap()
        .into_server(handle.clone());
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_task = tokio::spawn(async move {
        let _ = server
            .run_with_signal(async move {
                let _ = shutdown_rx.await;
            })
            .await;
    });

    let responder = tokio::spawn(async move {
        if let Some(GatewayCommand::RefreshNetwork { force, guard }) = rx.recv().await {
            assert!(force);
            guard.complete(Ok(NetworkRefreshTriggerResponse {
                status: RefreshStatus::Applied,
                message: "rebuilt".to_string(),
                updated_nft: true,
                policy_route_repaired: true,
                lan_ipv4_cidrs: vec!["192.168.1.0/24".to_string()],
                lan_ipv6_cidrs: vec!["fe80::/10".to_string(), "fc00::/7".to_string()],
            }));
        }
    });

    let uds_res = client.refresh_network(true).await.unwrap();
    assert_eq!(uds_res.status, RefreshStatus::Applied, "{uds_res:?}");
    assert!(uds_res.updated_nft);
    assert!(uds_res.policy_route_repaired);
    responder.await.unwrap();

    // 3. HTTP API checks: standby -> 409 Conflict, running+disabled -> 400 Bad Request, status exposes `network`.
    let web = WebSettings {
        enabled: true,
        studio: false,
        gateway: true,
        wan_access: false,
        listen: "127.0.0.1:0".to_string(),
        admin_token: "test-secret".to_string(),
        ..WebSettings::default()
    };
    let (standby_handle, _standby_rx) = make_handle(GatewayLifecycleState::Stopped, false);
    let standby_app = create_app(WebState::with_gateway(
        web.clone(),
        dir.clone(),
        Some(standby_handle),
    ));
    let standby_resp = standby_app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/gateway/refresh/network")
                .header("authorization", "Bearer test-secret")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "force": false }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        standby_resp.status(),
        StatusCode::CONFLICT,
        "{standby_resp:?}"
    );

    let (disabled_handle, _disabled_rx) = make_handle(GatewayLifecycleState::Running, false);
    let disabled_app = create_app(WebState::with_gateway(
        web.clone(),
        dir.clone(),
        Some(disabled_handle),
    ));
    let disabled_resp = disabled_app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/gateway/refresh/network")
                .header("authorization", "Bearer test-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        disabled_resp.status(),
        StatusCode::BAD_REQUEST,
        "{disabled_resp:?}"
    );

    let status_app = create_app(WebState::with_gateway(web, dir.clone(), Some(handle)));
    let status_resp = status_app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/gateway/status")
                .header("authorization", "Bearer test-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_resp.status(), StatusCode::OK, "{status_resp:?}");
    let bytes = axum::body::to_bytes(status_resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(payload["network"]["enabled"], true);
    assert_eq!(payload["network"]["watcherActive"], true);
    assert_eq!(
        payload["network"]["appliedLanIpv4Cidrs"],
        json!(["192.168.1.0/24"])
    );

    let _ = shutdown_tx.send(());
    let _ = server_task.await;
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_gateway_status_snapshot_backward_compat_defaults_network() {
    let old_json = json!({
        "running": true,
        "lifecycle": "running",
        "network_capture_active": true,
        "gateway_pid": 123,
        "started_at": "2026-12-30T00:00:00Z",
        "sing_box_pid": 456,
        "source": {
            "locator": "/etc/canto/source.json",
            "kind": "file",
            "startup_source": "file",
            "refresh_interval_secs": 0,
            "in_flight": false,
            "consecutive_failures": 0,
            "schedule_mode": "disabled"
        },
        "cn_ip": {
            "enabled": false,
            "cidr_count": 0,
            "configured_sources": [],
            "refresh_interval_secs": 0,
            "in_flight": false,
            "consecutive_failures": 0,
            "schedule_mode": "disabled"
        },
        "sing_box": {
            "binary_path": "/usr/bin/sing-box",
            "managed": false,
            "version_spec": "latest",
            "asset_target": "linux-amd64",
            "keep_backup": true,
            "has_backup": false,
            "in_flight": false
        }
    });
    let snap: GatewayStatusSnapshot = serde_json::from_value(old_json).unwrap();
    assert!(!snap.network.enabled);
    assert!(!snap.network.watcher_active);
    assert!(snap.network.applied_lan_ipv4_cidrs.is_empty());
    assert!(snap.network.applied_lan_ipv6_cidrs.is_empty());
}
