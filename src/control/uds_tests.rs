#[cfg(unix)]
use super::*;
#[cfg(unix)]
use crate::config::{RefreshStatus, SourceLocator, SourceLocatorKind, StartupLoadSource};
#[cfg(unix)]
use crate::control::state::{GatewayCommand, InitialCnIpStatusConfig, InitialStatusConfig};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use tokio::sync::oneshot;

#[cfg(unix)]
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "canto_uds_{name}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
fn make_handle(
    cn_ip: InitialCnIpStatusConfig,
) -> (
    GatewayControlHandle,
    tokio::sync::mpsc::Receiver<GatewayCommand>,
) {
    GatewayControlHandle::new(InitialStatusConfig {
        locator: SourceLocator::parse("https://example.com/sub").unwrap(),
        startup_source: StartupLoadSource::Live,
        startup_fallback_error: None,
        source_interval: Some(std::time::Duration::from_secs(3600)),
        cn_ip,
        sing_box: crate::control::InitialSingBoxStatusConfig::default(),
    })
}

#[cfg(unix)]
#[tokio::test]
async fn test_uds_permissions_conflict_stale_cleanup_and_drop() {
    let dir = temp_dir("lifecycle");
    let sock = dir.join("canto.sock");
    let (handle, mut cmd_rx) = make_handle(InitialCnIpStatusConfig {
        enabled: true,
        disabled_reason: None,
        configured_sources: vec!["https://mirror.example/cn.txt".to_string()],
        active_source_url: None,
        cidr_count: 5,
        updated_at_unix: Some(1_767_225_600),
        downloaded_on_startup: true,
        startup_note: None,
        interval: Some(std::time::Duration::from_secs(604_800)),
        ipv6: crate::control::InitialCnIpv6StatusConfig::default(),
    });

    let server = ControlServer::bind(sock.clone(), handle.clone())
        .await
        .unwrap();
    let mode = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let (tx, rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = rx.await;
            })
            .await
    });

    let conflict = ensure_no_active_instance(&sock).await.unwrap_err();
    assert!(matches!(conflict, CantoError::Conflict(_)), "{conflict}");

    let client = ControlClient::new(sock.clone());
    let status = client.status().await.unwrap();
    assert!(status.running);
    assert_eq!(status.source.kind, SourceLocatorKind::Url);
    assert!(status.cn_ip.enabled);
    assert_eq!(status.cn_ip.cidr_count, 5);

    let refresh_task = {
        let client = client.clone();
        tokio::spawn(async move { client.refresh_source(false).await })
    };
    let GatewayCommand::RefreshSource { guard, .. } = cmd_rx.recv().await.unwrap() else {
        panic!("expected RefreshSource");
    };
    assert!(client.status().await.unwrap().source.in_flight);
    guard.complete(Ok(RefreshTriggerResponse {
        status: RefreshStatus::Unchanged,
        message: "unchanged".to_string(),
        restarted_sing_box: false,
        sing_box_pid: None,
        source: "https://example.com/sub".to_string(),
    }));
    let res = refresh_task.await.unwrap().unwrap();
    assert_eq!(res.status, RefreshStatus::Unchanged, "{res:?}");

    let cn_task = {
        let client = client.clone();
        tokio::spawn(async move { client.refresh_cn_ip(true).await })
    };
    let GatewayCommand::RefreshCnIp {
        force: cn_force,
        guard: cn_guard,
    } = cmd_rx.recv().await.unwrap()
    else {
        panic!("expected RefreshCnIp");
    };
    assert!(cn_force);
    assert!(client.status().await.unwrap().cn_ip.in_flight);
    cn_guard.complete(Ok(CnIpRefreshTriggerResponse {
        status: RefreshStatus::Applied,
        message: "applied".to_string(),
        updated_nft: true,
        cidr_count: 8,
        active_source_url: Some("https://mirror.example/cn.txt".to_string()),
        ipv6_cidr_count: None,
        ipv6_active_source_url: None,
        ipv6_status: None,
    }));
    let cn_res = cn_task.await.unwrap().unwrap();
    assert_eq!(cn_res.status, RefreshStatus::Applied, "{cn_res:?}");
    assert_eq!(cn_res.cidr_count, 8);

    let _ = tx.send(());
    task.await.unwrap().unwrap();
    assert!(!sock.exists());

    assert!(client.status_if_running().await.unwrap().is_none());
    let offline_err = client.refresh_cn_ip(false).await.unwrap_err().to_string();
    assert!(offline_err.contains("update-cn-ip"), "{offline_err}");

    let _stale = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    drop(_stale);
    assert!(sock.exists());
    ensure_no_active_instance(&sock).await.unwrap();
    assert!(!sock.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn test_uds_refresh_cn_ip_disabled_returns_error() {
    let dir = temp_dir("cn_ip_disabled");
    let sock = dir.join("canto.sock");
    let (handle, _cmd_rx) = make_handle(InitialCnIpStatusConfig::disabled(
        Vec::new(),
        "network.bypass_cn is false",
    ));
    let server = ControlServer::bind(sock.clone(), handle).await.unwrap();
    let (tx, rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = rx.await;
            })
            .await
    });
    let client = ControlClient::new(sock);
    let st = client.status().await.unwrap();
    assert!(!st.cn_ip.enabled);
    let err = client.refresh_cn_ip(false).await.unwrap_err().to_string();
    assert!(err.contains("bypass_cn"), "{err}");
    let _ = tx.send(());
    task.await.unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn test_uds_sing_box_conflict_and_offline_hint() {
    let dir = temp_dir("sb_conflict");
    let sock = dir.join("canto.sock");
    let (handle, mut cmd_rx) = make_handle(InitialCnIpStatusConfig::disabled(
        Vec::new(),
        "network.bypass_cn is false",
    ));
    let server = ControlServer::bind(sock.clone(), handle).await.unwrap();
    let (tx, rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = rx.await;
            })
            .await
    });

    let client = ControlClient::new(sock.clone());
    assert!(is_control_socket_active(&sock).await.unwrap());
    let st = client.status().await.unwrap();
    assert!(!st.sing_box.in_flight);

    let c1 = client.clone();
    let t1 = tokio::spawn(async move { c1.update_sing_box(None, false).await });
    let GatewayCommand::UpdateSingBox { guard, .. } = cmd_rx.recv().await.unwrap() else {
        panic!("expected UpdateSingBox");
    };
    assert!(client.status().await.unwrap().sing_box.in_flight);
    assert!(matches!(
        client.update_sing_box(None, true).await,
        Err(CantoError::Conflict(_))
    ));
    assert!(matches!(
        client.rollback_sing_box().await,
        Err(CantoError::Conflict(_))
    ));

    guard.complete(Ok(SingBoxUpdateResponse {
        status: crate::control::SingBoxUpdateStatus::UpToDate,
        message: "up to date".to_string(),
        previous_version: Some("1.14.9".to_string()),
        current_version: Some("1.14.9".to_string()),
        target_version: Some("1.14.9".to_string()),
        restarted_sing_box: false,
        sing_box_pid: None,
    }));
    let sb_res = t1.await.unwrap().unwrap();
    assert_eq!(
        sb_res.status,
        crate::control::SingBoxUpdateStatus::UpToDate,
        "{sb_res:?}"
    );

    let _ = tx.send(());
    task.await.unwrap().unwrap();
    assert!(!is_control_socket_active(&sock).await.unwrap());
    let off_up = client
        .update_sing_box(None, false)
        .await
        .unwrap_err()
        .to_string();
    assert!(off_up.contains("install"), "{off_up}");
    let off_rb = client.rollback_sing_box().await.unwrap_err().to_string();
    assert!(off_rb.contains("--offline"), "{off_rb}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn test_bound_control_socket_prevents_race_and_cleans_up_on_drop() {
    let dir = temp_dir("bound_guard");
    let sock = dir.join("canto.sock");

    let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
    assert!(sock.exists());
    let conflict = BoundControlSocket::bind(sock.clone()).await;
    assert!(matches!(conflict, Err(CantoError::Conflict(_))));
    drop(bound);
    assert!(!sock.exists());

    let _ = std::fs::remove_dir_all(&dir);
}
