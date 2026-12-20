#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use canto::config::WebSettings;
use canto::web::WebState;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub fn temp_work_dir() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "canto_web_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

pub fn test_settings() -> WebSettings {
    WebSettings {
        enabled: true,
        listen: "127.0.0.1:5800".to_string(),
        admin_token: "test_secret_token".to_string(),
        public_url: None,
        ..WebSettings::default()
    }
}

pub fn test_state(settings: WebSettings) -> (WebState, PathBuf) {
    let dir = temp_work_dir();
    (WebState::new(settings, dir.clone()), dir)
}

pub fn auth_req(method: &str, uri: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer test_secret_token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .unwrap()
}

pub async fn json_body(response: axum::http::Response<Body>) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    (status, value)
}

#[derive(Clone)]
pub struct MockFeed {
    pub inner: Arc<Mutex<(StatusCode, String)>>,
    pub hits: Arc<std::sync::atomic::AtomicUsize>,
}

impl MockFeed {
    pub fn hit_count(&self) -> usize {
        self.hits.load(std::sync::atomic::Ordering::SeqCst)
    }
}

pub async fn spawn_feed_server(initial_body: &str) -> (String, MockFeed) {
    let feed = MockFeed {
        inner: Arc::new(Mutex::new((StatusCode::OK, initial_body.to_string()))),
        hits: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    };
    let app = Router::new()
        .route("/sub", get(mock_feed_handler))
        .with_state(feed.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}/sub"), feed)
}

async fn mock_feed_handler(
    axum::extract::State(feed): axum::extract::State<MockFeed>,
) -> axum::response::Response {
    feed.hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let (status, body) = feed.inner.lock().unwrap().clone();
    (status, body).into_response()
}
