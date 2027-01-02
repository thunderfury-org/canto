mod gateway_console_common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use canto::config::{GatewayConfig, gateway_config_path, save_gateway_config};
use canto::control::{
    ConfigChangeTier, GatewayActionResponse, GatewayCommand, GatewayLifecycleState,
    InitialCnIpStatusConfig,
};
use canto::error::CantoError;
use canto::web::{WebState, create_app};
use gateway_console_common::{
    gateway_web_settings, make_control, read_json, temp_dir, write_fake_sing_box,
};
use serde_json::json;
use std::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

#[tokio::test]
async fn test_gateway_status_config_preview_and_test_source_zero_disk_writes() {
    let dir = temp_dir("config_preview");
    let (handle, _rx) = make_control(GatewayLifecycleState::Uninitialized);
    let app = create_app(WebState::with_gateway(
        gateway_web_settings("secret123", false, true),
        dir.clone(),
        Some(handle),
    ));

    // GET /api/gateway/status returns lifecycle, 3 observability snapshots, diagnostics, clashApiUiUrl.
    let (code, status) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/gateway/status")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(status["lifecycle"], "uninitialized");
    assert_eq!(status["clashApiUiUrl"], "http://192.168.1.1:9090/ui");
    assert_eq!(status["recovery"]["mode"], "idle");
    assert_eq!(status["recovery"]["startupDelaySecs"], 0);
    assert_eq!(status["recovery"]["inFlight"], false);
    assert_eq!(status["recovery"]["consecutiveFailures"], 0);
    assert!(status["source"]["locator"].is_string());
    assert!(status["cnIp"]["enabled"].is_boolean());
    assert!(status["cnIp"]["ipv6"]["enabled"].is_boolean());
    assert!(status["singBox"]["versionSpec"].is_string());
    assert!(status["diagnostics"]["captureIntent"].is_object());
    assert_eq!(
        status["diagnostics"]["captureIntent"]["ipv6"],
        "passthrough"
    );
    assert!(status["diagnostics"]["fakeipIpv6"].is_array());

    // GET /api/gateway/config when uninitialized -> initialized: false
    let (code, cfg_resp) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/gateway/config")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(cfg_resp["initialized"], false);
    assert_eq!(cfg_resp["config"]["startupDelaySecs"], 0);
    assert!(cfg_resp["config"]["network"].is_object());

    // PUT /api/gateway/config rejects startupDelaySecs > 3600
    let mut bad_delay_cfg = cfg_resp["config"].clone();
    bad_delay_cfg["startupDelaySecs"] = json!(3601);
    let (code, _) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/gateway/config")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(bad_delay_cfg.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    // preview-nft returns ruleset without creating gateway.json (and supports ipv6 + fakeipIpv6)
    let mut net_dto = cfg_resp["config"]["network"].clone();
    net_dto["enabled"] = json!(true);
    net_dto["ipv6"] = json!("tproxy");
    net_dto["lanCidrs"] = json!(["192.168.50.0/24"]);
    net_dto["docker"] = json!(true);
    net_dto["dockerIpv6Cidrs"] = json!(["fd00:d0c::/64"]);
    let (code, preview) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/config/preview-nft")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "network": net_dto,
                            "fakeipIpv6": ["fc00::/18"]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    let preview_rules = preview["ruleset"].as_str().unwrap();
    assert!(preview_rules.contains("table inet canto"));
    assert!(preview_rules.contains("set reserved_ipv6"));
    assert!(preview_rules.contains("set fakeip_ipv6"));
    assert!(preview_rules.contains("fc00::/18"));
    assert!(preview_rules.contains("set docker_ipv6"));
    assert!(preview_rules.contains("fd00:d0c::/64"));
    assert!(preview["warnings"].is_array());
    assert!(!gateway_config_path(&dir).exists());

    // Invalid network -> 400
    let mut bad_net = net_dto;
    bad_net["fwmark"] = json!(100);
    bad_net["routingMark"] = json!(100);
    let (code, _) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/config/preview-nft")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "network": bad_net }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    // test-source succeeds with fake sing-box and writes zero files to work_dir.
    #[cfg(unix)]
    {
        let src_dir = temp_dir("test_src_only");
        let fake_bin = write_fake_sing_box(&src_dir);
        let src_file = src_dir.join("source.json");
        fs::write(
            &src_file,
            serde_json::to_string(&json!({
                "dns": {
                    "servers": [
                        { "type": "fakeip", "tag": "fakeip", "inet4_range": "198.18.0.0/15", "inet6_range": "fc00::/18" }
                    ]
                },
                "inbounds": [],
                "outbounds": [{ "type": "direct", "tag": "direct" }],
                "route": { "rules": [] },
                "experimental": { "clash_api": { "external_controller": "0.0.0.0:9090" } }
            }))
            .unwrap(),
        )
        .unwrap();

        let (code, test_resp) = read_json(
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/config/test-source")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "source": src_file.display().to_string(),
                            "binary": fake_bin.display().to_string(),
                            "hostsEnabled": false
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(code, StatusCode::OK, "{test_resp}");
        assert_eq!(test_resp["ok"], true);
        assert_eq!(test_resp["fakeipIpv4"], json!(["198.18.0.0/15"]));
        assert_eq!(test_resp["fakeipIpv6"], json!(["fc00::/18"]));
        assert_eq!(test_resp["clashApiPort"], 9090);
        assert_eq!(test_resp["hasSniffRule"], false);
        assert!(!gateway_config_path(&dir).exists());
        assert!(!dir.join("config.json").exists());
        assert!(!dir.join("source-cache.json").exists());
        let _ = fs::remove_dir_all(&src_dir);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_gateway_lifecycle_actions_put_config_rollback_and_conflicts() {
    let dir = temp_dir("actions");
    let (handle, mut rx) = make_control(GatewayLifecycleState::Running);
    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.source = "/tmp/source.json".to_string();
    save_gateway_config(&dir, &cfg).unwrap();

    let dir_for_task = dir.clone();
    let responder = tokio::spawn(async move {
        let mut count = 0;
        while let Some(cmd) = rx.recv().await {
            count += 1;
            match cmd {
                GatewayCommand::RestartSingBox { guard } => {
                    guard.complete(Ok(GatewayActionResponse {
                        lifecycle: GatewayLifecycleState::Running,
                        message: "restarted".to_string(),
                        sing_box_pid: Some(4321),
                        network_capture_active: true,
                        restarted_sing_box: true,
                        updated_nft: false,
                        config_tier: None,
                    }));
                }
                GatewayCommand::ApplyGatewayConfig { config, guard } => {
                    if count == 2 {
                        guard.complete(Err(CantoError::ConfigRolledBack("bad exit".to_string())));
                    } else {
                        save_gateway_config(&dir_for_task, &config).unwrap();
                        guard.complete(Ok(GatewayActionResponse {
                            lifecycle: GatewayLifecycleState::Running,
                            message: "applied".to_string(),
                            sing_box_pid: Some(5432),
                            network_capture_active: true,
                            restarted_sing_box: true,
                            updated_nft: true,
                            config_tier: Some(ConfigChangeTier::Tier2RestartRequired),
                        }));
                    }
                }
                GatewayCommand::StopGateway { guard } => {
                    guard.complete(Ok(GatewayActionResponse {
                        lifecycle: GatewayLifecycleState::Stopped,
                        message: "stopped".to_string(),
                        sing_box_pid: None,
                        network_capture_active: false,
                        restarted_sing_box: false,
                        updated_nft: true,
                        config_tier: None,
                    }));
                }
                GatewayCommand::InstallStandbySingBox { guard, .. } => {
                    guard.complete(Err(CantoError::Conflict("gateway is running".to_string())));
                }
                _ => {}
            }
        }
    });

    let app = create_app(WebState::with_gateway(
        gateway_web_settings("secret123", false, true),
        dir.clone(),
        Some(handle),
    ));

    // Restart succeeds
    let (code, body) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/restart")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["restartedSingBox"], true);
    assert_eq!(body["singBoxPid"], 4321);

    // Get config and PUT config with simulated rollback
    let (_, cfg_resp) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/gateway/config")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let (code, rb) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/gateway/config")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(cfg_resp["config"].to_string()))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(rb["rolledBack"], true);

    // Subsequent PUT succeeds
    let (code, applied) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/gateway/config")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(cfg_resp["config"].to_string()))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(applied["restartedSingBox"], true);
    assert_eq!(applied["updatedNft"], true);
    assert_eq!(applied["rolledBack"], false);

    // Standby install while running returns 409 Conflict
    let (code, _) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/singbox/install")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::CONFLICT);

    // Stop succeeds
    let (code, stopped) = read_json(
        app.oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/gateway/stop")
                .header(header::AUTHORIZATION, "Bearer secret123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(stopped["lifecycle"], "stopped");

    responder.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_gateway_refresh_singbox_start_and_test_source_error() {
    use canto::config::RefreshStatus;
    use canto::control::{
        CnIpRefreshTriggerResponse, RefreshTriggerResponse, SingBoxUpdateResponse,
        SingBoxUpdateStatus,
    };
    use tokio::net::TcpListener;

    let dir = temp_dir("ops_extra");
    // Local mock GitHub release endpoint for read-only POST /api/gateway/singbox/check.
    let mock_gh = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_gh_addr = mock_gh.local_addr().unwrap();
    let gh_task = tokio::spawn(async move {
        if let Ok((mut sock, _)) = mock_gh.accept().await {
            let mut req_buf = [0u8; 2048];
            let _ = sock.read(&mut req_buf).await;
            let body = json!([
                {
                    "tag_name": "v1.14.2",
                    "prerelease": false,
                    "draft": false,
                    "assets": [
                        {
                            "name": "sing-box-1.14.2-linux-amd64-musl.tar.gz",
                            "browser_download_url": format!("http://{mock_gh_addr}/dl/musl.tar.gz"),
                            "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
                        },
                        {
                            "name": "sing-box-1.14.2-linux-amd64.tar.gz",
                            "browser_download_url": format!("http://{mock_gh_addr}/dl/glibc.tar.gz")
                        },
                        {
                            "name": "sing-box-1.14.2-linux-arm64-musl.tar.gz",
                            "browser_download_url": format!("http://{mock_gh_addr}/dl/arm64-musl.tar.gz")
                        },
                        {
                            "name": "sing-box-1.14.2-linux-arm64.tar.gz",
                            "browser_download_url": format!("http://{mock_gh_addr}/dl/arm64.tar.gz")
                        },
                        {
                            "name": "sing-box_1.14.2_checksums.txt",
                            "browser_download_url": format!("http://{mock_gh_addr}/dl/checksums.txt")
                        }
                    ]
                }
            ])
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let mut cfg = GatewayConfig::default_for_work_dir(&dir);
    cfg.enabled = true;
    cfg.singbox.source = "/tmp/source.json".to_string();
    cfg.singbox.update.api_base_url = Some(format!("http://{mock_gh_addr}"));
    cfg.singbox.update.target = Some("linux-amd64-musl".to_string());
    save_gateway_config(&dir, &cfg).unwrap();

    let (handle, mut rx) = make_control(GatewayLifecycleState::Running);
    let responder = tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            match cmd {
                GatewayCommand::StartGateway { guard } => {
                    guard.complete(Ok(GatewayActionResponse {
                        lifecycle: GatewayLifecycleState::Running,
                        message: "already running".to_string(),
                        sing_box_pid: Some(1111),
                        network_capture_active: true,
                        restarted_sing_box: false,
                        updated_nft: false,
                        config_tier: None,
                    }));
                }
                GatewayCommand::RefreshSource { force, guard } => {
                    guard.complete(Ok(RefreshTriggerResponse {
                        status: RefreshStatus::Applied,
                        message: format!("force={force}"),
                        restarted_sing_box: true,
                        sing_box_pid: Some(2222),
                        source: "https://example.com/sub.json".to_string(),
                    }));
                }
                GatewayCommand::RefreshCnIp { force, guard } => {
                    guard.complete(Ok(CnIpRefreshTriggerResponse {
                        status: RefreshStatus::NotModified,
                        message: format!("force={force}"),
                        updated_nft: false,
                        cidr_count: 1234,
                        active_source_url: Some("https://example.com/cn.txt".to_string()),
                        ipv6_cidr_count: None,
                        ipv6_active_source_url: None,
                        ipv6_status: None,
                    }));
                }
                GatewayCommand::UpdateSingBox {
                    version,
                    force,
                    guard,
                } => {
                    guard.complete(Ok(SingBoxUpdateResponse {
                        status: SingBoxUpdateStatus::Applied,
                        message: format!("updated version={version:?} force={force}"),
                        previous_version: Some("1.14.0".to_string()),
                        current_version: Some("1.14.2".to_string()),
                        target_version: Some("1.14.2".to_string()),
                        restarted_sing_box: true,
                        sing_box_pid: Some(3333),
                    }));
                }
                GatewayCommand::RollbackSingBox { guard } => {
                    guard.complete(Ok(SingBoxUpdateResponse {
                        status: SingBoxUpdateStatus::RolledBack,
                        message: "rolled back".to_string(),
                        previous_version: Some("1.14.2".to_string()),
                        current_version: Some("1.14.0".to_string()),
                        target_version: Some("1.14.0".to_string()),
                        restarted_sing_box: true,
                        sing_box_pid: Some(4444),
                    }));
                }
                _ => {}
            }
        }
    });

    // Enable cn_ip on snapshot so refresh_cn_ip dispatches through the control channel.
    handle.reconfigure_cn_ip_observability(InitialCnIpStatusConfig {
        enabled: true,
        disabled_reason: None,
        configured_sources: vec!["https://example.com/cn.txt".to_string()],
        active_source_url: Some("https://example.com/cn.txt".to_string()),
        cidr_count: 1234,
        updated_at_unix: None,
        downloaded_on_startup: true,
        startup_note: None,
        interval: None,
        ipv6: canto::control::InitialCnIpv6StatusConfig::default(),
    });

    let app = create_app(WebState::with_gateway(
        gateway_web_settings("secret123", false, true),
        dir.clone(),
        Some(handle),
    ));

    // start
    let (code, body) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/start")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["lifecycle"], "running");

    // refresh/source with explicit force=true
    let (code, body) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/refresh/source")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"force":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["status"], "applied");
    assert_eq!(body["message"], "force=true");
    assert_eq!(body["restartedSingBox"], true);
    assert_eq!(body["singBoxPid"], 2222);

    // refresh/cn-ip with empty body (defaults force=false)
    let (code, body) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/refresh/cn-ip")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["status"], "not_modified");
    assert_eq!(body["cidrCount"], 1234);

    // singbox/check (read-only, zero disk write)
    let (code, body) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/singbox/check")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["targetVersion"], "1.14.2");
    assert_eq!(body["assetTarget"], "linux-amd64-musl");
    assert!(!dir.join("sing-box.meta.json").exists());

    // singbox/update
    let (code, body) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/singbox/update")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"version":"1.14.2","force":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["status"], "applied");
    assert_eq!(body["currentVersion"], "1.14.2");

    // singbox/rollback
    let (code, body) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/gateway/singbox/rollback")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["status"], "rolled_back");
    assert_eq!(body["currentVersion"], "1.14.0");

    // test-source invalid file returns 400 and does not touch config.json
    let (code, body) = read_json(
        app.oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/gateway/config/test-source")
                .header(header::AUTHORIZATION, "Bearer secret123")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "source": dir.join("missing.json").display().to_string() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");
    assert!(!dir.join("config.json").exists());

    responder.abort();
    gh_task.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_gateway_status_reports_corrupt_gateway_json_as_last_error() {
    let dir = temp_dir("corrupt_cfg");
    fs::write(gateway_config_path(&dir), "{ not valid json").unwrap();
    let (handle, _rx) = make_control(GatewayLifecycleState::Error);
    let app = create_app(WebState::with_gateway(
        gateway_web_settings("secret123", false, true),
        dir.clone(),
        Some(handle),
    ));

    let (code, body) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/gateway/status")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body["lifecycle"], "error");
    assert!(
        body["lastError"]
            .as_str()
            .unwrap()
            .contains("gateway config")
    );

    // GET /api/gateway/config returns editable fallback config + loadError so Web can recover.
    let (code, cfg_body) = read_json(
        app.oneshot(
            Request::builder()
                .uri("/api/gateway/config")
                .header(header::AUTHORIZATION, "Bearer secret123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(cfg_body["initialized"], false);
    assert!(cfg_body["config"]["network"].is_object());
    assert!(
        cfg_body["loadError"]
            .as_str()
            .unwrap()
            .contains("gateway config")
    );
    let _ = fs::remove_dir_all(&dir);
}
