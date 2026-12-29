mod gateway_console_common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use canto::control::GatewayLifecycleState;
use canto::web::{WebState, auth_file_path, create_app};
use gateway_console_common::{
    gateway_web_settings, make_control, read_json, req_with_peer, temp_dir,
};
use serde_json::json;
use std::fs;
use tower::ServiceExt;

#[tokio::test]
async fn test_capabilities_and_status_across_modes() {
    // Pure Studio
    let dir = temp_dir("caps_studio");
    let state = WebState::new(gateway_web_settings("secret123", true, false), dir.clone());
    let app = create_app(state);
    let (code, caps) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/capabilities")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        caps,
        json!({
            "studioEnabled": true,
            "gatewayEnabled": false,
            "setupRequired": false,
            "passwordEnvLocked": false,
            "wanAccess": false
        })
    );
    let (code, status) = read_json(
        app.oneshot(
            Request::builder()
                .uri("/api/status")
                .header(header::AUTHORIZATION, "Bearer secret123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(status["status"], "ok");
    assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
    assert!(status["startedAt"].is_string());
    assert!(status["uptimeSecs"].is_u64());
    assert_eq!(status["sourceRefreshTtlSecs"], 3600);
    assert_eq!(status["studioEnabled"], true);
    assert_eq!(status["gatewayEnabled"], false);
    assert_eq!(status["setupRequired"], false);
    assert_eq!(status["passwordEnvLocked"], false);
    assert_eq!(status["wanAccess"], false);
    assert_eq!(status["bootstrap"]["workDir"], dir.display().to_string());
    assert_eq!(status["bootstrap"]["listen"], "127.0.0.1:0");
    let _ = fs::remove_dir_all(&dir);

    // Pure Gateway uninitialized (setup required)
    let dir = temp_dir("caps_gw");
    let state = WebState::new(gateway_web_settings("", false, true), dir.clone());
    let app = create_app(state);
    let (code, caps) = read_json(
        app.oneshot(
            Request::builder()
                .uri("/api/auth/capabilities")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(caps["studioEnabled"], false);
    assert_eq!(caps["gatewayEnabled"], true);
    assert_eq!(caps["setupRequired"], true);
    assert_eq!(caps["passwordEnvLocked"], false);
    let _ = fs::remove_dir_all(&dir);

    // Hybrid + env locked
    let dir = temp_dir("caps_hybrid");
    let mut web = gateway_web_settings("envsecret", true, true);
    web.admin_token_from_env = true;
    web.wan_access = true;
    let state = WebState::new(web, dir.clone());
    let app = create_app(state);
    let (code, caps) = read_json(
        app.oneshot(
            Request::builder()
                .uri("/api/auth/capabilities")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        caps,
        json!({
            "studioEnabled": true,
            "gatewayEnabled": true,
            "setupRequired": false,
            "passwordEnvLocked": true,
            "wanAccess": true
        })
    );
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_auth_setup_enforcement_and_private_ip_matrix() {
    // Pure Studio refuses setup even on loopback.
    let studio_dir = temp_dir("setup_studio");
    let studio_app = create_app(WebState::new(
        gateway_web_settings("", true, false),
        studio_dir.clone(),
    ));
    let resp = studio_app
        .oneshot(req_with_peer(
            "POST",
            "/api/auth/setup",
            Some("127.0.0.1"),
            Body::from(r#"{"password":"validpassword1"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let _ = fs::remove_dir_all(&studio_dir);

    // Private IP cases each succeed cleanly on fresh work_dir and persist 0600 auth.json.
    for (idx, ip) in [
        "127.0.0.1",
        "192.168.1.10",
        "[::ffff:192.168.1.10]",
        "[fd00::1]",
    ]
    .iter()
    .enumerate()
    {
        let dir = temp_dir(&format!("setup_priv_{idx}"));
        let app = create_app(WebState::new(
            gateway_web_settings("", false, true),
            dir.clone(),
        ));

        if idx == 0 {
            // Public IP rejected 403
            let pub_resp = app
                .clone()
                .oneshot(req_with_peer(
                    "POST",
                    "/api/auth/setup",
                    Some("8.8.8.8"),
                    Body::from(r#"{"password":"validpassword1"}"#),
                ))
                .await
                .unwrap();
            assert_eq!(pub_resp.status(), StatusCode::FORBIDDEN);

            // Missing ConnectInfo fails closed 403
            let miss_resp = app
                .clone()
                .oneshot(req_with_peer(
                    "POST",
                    "/api/auth/setup",
                    None,
                    Body::from(r#"{"password":"validpassword1"}"#),
                ))
                .await
                .unwrap();
            assert_eq!(miss_resp.status(), StatusCode::FORBIDDEN);

            // Short password rejected 400
            let short_resp = app
                .clone()
                .oneshot(req_with_peer(
                    "POST",
                    "/api/auth/setup",
                    Some("127.0.0.1"),
                    Body::from(r#"{"password":"short"}"#),
                ))
                .await
                .unwrap();
            assert_eq!(short_resp.status(), StatusCode::BAD_REQUEST);
        }

        let ok_resp = app
            .clone()
            .oneshot(req_with_peer(
                "POST",
                "/api/auth/setup",
                Some(ip),
                Body::from(r#"{"password":"validpassword1"}"#),
            ))
            .await
            .unwrap();
        assert_eq!(ok_resp.status(), StatusCode::OK, "failed for peer {ip}");
        let set_cookie = ok_resp
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(set_cookie.starts_with("canto_admin_token=v1."));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Lax"));
        assert!(set_cookie.contains("Path=/"));

        let cookie_pair = set_cookie.split(';').next().unwrap();
        let status_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .header(header::COOKIE, cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_resp.status(), StatusCode::OK);

        // Already configured returns 409 Conflict (even with short password).
        let conflict_resp = app
            .oneshot(req_with_peer(
                "POST",
                "/api/auth/setup",
                Some("127.0.0.1"),
                Body::from(r#"{"password":"x"}"#),
            ))
            .await
            .unwrap();
        assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(auth_file_path(&dir))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

#[tokio::test]
async fn test_auth_password_rotation_and_env_lock() {
    // Env-locked returns 409 Conflict.
    let env_dir = temp_dir("pw_env");
    let mut env_web = gateway_web_settings("envsecret1", false, true);
    env_web.admin_token_from_env = true;
    let env_app = create_app(WebState::new(env_web, env_dir.clone()));
    let resp = env_app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/password")
                .header(header::AUTHORIZATION, "Bearer envsecret1")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"currentPassword":"envsecret1","newPassword":"newpassword2"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let _ = fs::remove_dir_all(&env_dir);

    // Normal rotation: wrong current -> 400, short new -> 400, valid -> rotates cookie.
    let dir = temp_dir("pw_rotate");
    let app = create_app(WebState::new(
        gateway_web_settings("initialpass1", false, true),
        dir.clone(),
    ));
    let verify_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/verify")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"token":"initialpass1"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let old_cookie = verify_resp
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    let wrong_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/password")
                .header(header::COOKIE, &old_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"currentPassword":"wrong","newPassword":"newpassword2"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong_resp.status(), StatusCode::BAD_REQUEST);

    let short_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/password")
                .header(header::COOKIE, &old_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"currentPassword":"initialpass1","newPassword":"short"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(short_resp.status(), StatusCode::BAD_REQUEST);

    let ok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/password")
                .header(header::COOKIE, &old_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"currentPassword":"initialpass1","newPassword":"newpassword2"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let new_cookie = ok_resp
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // Old cookie invalidated immediately -> 401.
    let old_check = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .header(header::COOKIE, &old_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(old_check.status(), StatusCode::UNAUTHORIZED);

    // New cookie works -> 200.
    let new_check = app
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .header(header::COOKIE, &new_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(new_check.status(), StatusCode::OK);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_gateway_route_gating_404_when_disabled_401_when_unauth() {
    let routes = [
        ("GET", "/api/gateway/status"),
        ("GET", "/api/gateway/config"),
        ("PUT", "/api/gateway/config"),
        ("POST", "/api/gateway/config/test-source"),
        ("POST", "/api/gateway/config/preview-nft"),
        ("POST", "/api/gateway/start"),
        ("POST", "/api/gateway/stop"),
        ("POST", "/api/gateway/restart"),
        ("POST", "/api/gateway/refresh/source"),
        ("POST", "/api/gateway/refresh/cn-ip"),
        ("POST", "/api/gateway/singbox/check"),
        ("POST", "/api/gateway/singbox/install"),
        ("POST", "/api/gateway/singbox/update"),
        ("POST", "/api/gateway/singbox/rollback"),
        ("GET", "/api/gateway/logs"),
        ("GET", "/api/gateway/logs/stream"),
    ];

    let dir_off = temp_dir("gate_off");
    let app_off = create_app(WebState::new(
        gateway_web_settings("secret123", true, false),
        dir_off.clone(),
    ));
    for (method, path) in routes {
        let resp = app_off
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "disabled {method} {path}"
        );
        let resp_auth = app_off
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp_auth.status(),
            StatusCode::NOT_FOUND,
            "disabled auth {method} {path}"
        );
    }
    let _ = fs::remove_dir_all(&dir_off);

    let dir_on = temp_dir("gate_on");
    let (handle, _rx) = make_control(GatewayLifecycleState::Stopped);
    let app_on = create_app(WebState::with_gateway(
        gateway_web_settings("secret123", false, true),
        dir_on.clone(),
        Some(handle),
    ));
    for (method, path) in routes {
        let resp = app_on
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "unauth {method} {path}"
        );
    }
    let _ = fs::remove_dir_all(&dir_on);
}
