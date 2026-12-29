use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use canto::config::WebSettings;
use canto::web::{WebState, create_app};
use std::fs;
use std::path::PathBuf;
use tower::ServiceExt;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "canto_web_sec_{name}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn test_no_wildcard_cors_and_cookie_csrf_guard() {
    let dir = temp_dir("csrf");
    let settings = WebSettings {
        enabled: true,
        studio: true,
        gateway: true,
        admin_token: "secret-pass-1".to_string(),
        ..WebSettings::default()
    };
    let state = WebState::new(settings, dir.clone());
    let signed = state.auth.issue_session_cookie().unwrap();
    let app = create_app(state);

    // 1. No Access-Control-Allow-Origin: * on responses.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .header(header::AUTHORIZATION, "Bearer secret-pass-1")
                .header(header::ORIGIN, "https://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );

    // 2. Cookie write with Sec-Fetch-Site: cross-site -> 403 Forbidden.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::COOKIE, format!("canto_admin_token={signed}"))
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 3. Cookie write with mismatched Origin vs Host -> 403 Forbidden.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::COOKIE, format!("canto_admin_token={signed}"))
                .header(header::HOST, "192.168.1.1:5800")
                .header(header::ORIGIN, "http://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 4. Cookie write with matching Origin and Host -> 200 OK.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::COOKIE, format!("canto_admin_token={signed}"))
                .header(header::HOST, "192.168.1.1:5800")
                .header(header::ORIGIN, "http://192.168.1.1:5800")
                .header("sec-fetch-site", "same-origin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 5. Authorization: Bearer write without Origin or with cross-site Origin -> allowed.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::AUTHORIZATION, "Bearer secret-pass-1")
                .header(header::ORIGIN, "https://cli.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 6. Unauthenticated cross-site /api/auth/setup -> 403 Forbidden.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::HOST, "192.168.1.1:5800")
                .header(header::ORIGIN, "http://evil.example")
                .body(Body::from(r#"{"password":"strongpass1"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .header("sec-fetch-site", "cross-site")
                .body(Body::from(r#"{"password":"strongpass1"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_studio_disabled_skips_studio_dir_and_unmounts_routes() {
    let dir = temp_dir("studio_off");
    let settings = WebSettings {
        enabled: true,
        studio: false,
        gateway: true,
        wan_access: false,
        admin_token: "secret-pass-2".to_string(),
        ..WebSettings::default()
    };
    let state = WebState::new(settings, dir.clone());
    assert!(state.studio.is_none());
    assert!(!dir.join("studio").exists());

    let app = create_app(state);

    // /api/status still works and exposes capability flags.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .header(header::AUTHORIZATION, "Bearer secret-pass-2")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["studioEnabled"], false);
    assert_eq!(json["gatewayEnabled"], true);
    assert_eq!(json["setupRequired"], false);
    assert_eq!(json["passwordEnvLocked"], false);
    assert_eq!(json["wanAccess"], false);

    for path in [
        "/api/sources",
        "/api/templates",
        "/api/profiles",
        "/api/rulesets/presets",
        "/sub/tok_any",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header(header::AUTHORIZATION, "Bearer secret-pass-2")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "expected 404 for {path} when studio=false"
        );
    }

    assert!(!dir.join("studio").exists());
    let _ = fs::remove_dir_all(&dir);
}
