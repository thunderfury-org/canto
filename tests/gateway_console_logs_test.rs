mod gateway_console_common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use canto::control::{GatewayLifecycleState, LogSource};
use canto::web::{WebServer, WebState, create_app};
use gateway_console_common::{gateway_web_settings, make_control, read_json, temp_dir};
use std::fs;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tower::ServiceExt;

#[tokio::test]
async fn test_gateway_logs_snapshot_and_sse_stream_replay_live_and_shutdown() {
    let dir = temp_dir("logs_sse");
    let (handle, _rx) = make_control(GatewayLifecycleState::Stopped);
    let log_buf = handle.log_buffer();
    log_buf.push(LogSource::Canto, "info", "replay canto 1");
    log_buf.push(LogSource::SingBox, "warn", "replay sb 2");

    // 1. REST logs endpoint supports filtering.
    let app = create_app(WebState::with_gateway(
        gateway_web_settings("secret123", false, true),
        dir.clone(),
        Some(handle.clone()),
    ));
    let (code, logs) = read_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/gateway/logs?source=sing_box&limit=5")
                    .header(header::AUTHORIZATION, "Bearer secret123")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    let entries = logs["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["message"], "replay sb 2");

    let (code, _) = read_json(
        app.oneshot(
            Request::builder()
                .uri("/api/gateway/logs?source=bogus")
                .header(header::AUTHORIZATION, "Bearer secret123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    // 2. Real TCP server SSE test: replay + live push + clean shutdown while client is open.
    let server = WebServer::new(gateway_web_settings("secret123", false, true), dir.clone())
        .with_gateway(handle);
    let bound = server.bind().await.unwrap();
    let addr = bound.local_addr();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_task = tokio::spawn(async move {
        bound
            .run_with_signal(async {
                let _ = shutdown_rx.await;
            })
            .await
    });

    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(
            format!(
                "GET /api/gateway/logs/stream?source=canto HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer secret123\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();

    let mut reader = BufReader::new(stream);
    let mut header_buf = String::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.unwrap();
        assert!(n > 0);
        header_buf.push_str(&line);
        if header_buf.ends_with("\r\n\r\n") {
            break;
        }
    }
    assert!(header_buf.contains("200 OK"), "{header_buf}");
    assert!(header_buf.contains("text/event-stream"), "{header_buf}");

    // Read replayed canto entry.
    let mut acc = String::new();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !acc.contains("replay canto 1") {
            let mut line = String::new();
            let n = reader.read_line(&mut line).await.unwrap();
            assert!(n > 0, "stream ended before replay: {acc}");
            acc.push_str(&line);
        }
    })
    .await
    .unwrap();
    assert!(!acc.contains("replay sb 2"));

    // Push live entries (one filtered out, one matching).
    log_buf.push(LogSource::SingBox, "info", "live sb filtered");
    log_buf.push(LogSource::Canto, "error", "live canto 3");

    tokio::time::timeout(Duration::from_secs(2), async {
        while !acc.contains("live canto 3") {
            let mut line = String::new();
            let n = reader.read_line(&mut line).await.unwrap();
            assert!(n > 0, "stream ended before live event: {acc}");
            acc.push_str(&line);
        }
    })
    .await
    .unwrap();
    assert!(!acc.contains("live sb filtered"));

    // Trigger server shutdown while SSE client is still connected: must terminate cleanly!
    let _ = shutdown_tx.send(());
    let server_res = tokio::time::timeout(Duration::from_secs(3), server_task)
        .await
        .expect("server hung waiting for SSE client");
    assert!(server_res.unwrap().is_ok());

    // Client stream also hits EOF promptly.
    let mut rest = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(2), reader.read_to_end(&mut rest)).await;
    assert_eq!(log_buf.receiver_count(), 0);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_gateway_sse_client_disconnect_releases_subscriber() {
    let dir = temp_dir("sse_disconnect");
    let (handle, _rx) = make_control(GatewayLifecycleState::Stopped);
    let log_buf = handle.log_buffer();
    let server = WebServer::new(gateway_web_settings("secret123", false, true), dir.clone())
        .with_gateway(handle);
    let bound = server.bind().await.unwrap();
    let addr = bound.local_addr();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_task = tokio::spawn(async move {
        bound
            .run_with_signal(async {
                let _ = shutdown_rx.await;
            })
            .await
    });

    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(
            format!(
                "GET /api/gateway/logs/stream HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer secret123\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();

    // Wait for response headers so subscription is active.
    let mut reader = BufReader::new(stream);
    let mut hdr = String::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.unwrap();
        assert!(n > 0);
        hdr.push_str(&line);
        if hdr.ends_with("\r\n\r\n") {
            break;
        }
    }
    assert_eq!(log_buf.receiver_count(), 1);

    // Drop client socket and push an event so the forwarder observes broken pipe / closed tx.
    drop(reader);
    tokio::time::timeout(Duration::from_secs(3), async {
        while log_buf.receiver_count() > 0 {
            log_buf.push(LogSource::Canto, "info", "probe after disconnect");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("SSE subscriber leaked after client disconnect");

    let _ = shutdown_tx.send(());
    assert!(
        tokio::time::timeout(Duration::from_secs(3), server_task)
            .await
            .unwrap()
            .unwrap()
            .is_ok()
    );
    let _ = fs::remove_dir_all(&dir);
}
