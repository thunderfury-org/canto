#![cfg(unix)]

use axum::Router;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use canto::config::{
    HttpFetcher, NetworkSettings, RefreshStatus, RuntimeConfigEngine, SingBoxValidator,
    SourceLocator, SourceLocatorKind, StartupLoadSource,
};
use canto::control::{
    BoundControlSocket, ControlClient, GatewayControlHandle, InitialCnIpStatusConfig,
    InitialStatusConfig, RefreshTrigger, ScheduleMode, control_socket_path, execute_source_refresh,
};
use canto::supervisor::{ProcessSupervisor, SupervisorTick, TickAction};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{Notify, oneshot, watch};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let idx = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "canto_gw_ctrl_{name}_{}_{}_{}",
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

fn write_fake_sing_box(dir: &Path) -> PathBuf {
    let path = dir.join("fake-sing-box");
    let script = r#"#!/bin/sh
case "$1" in
  version)
    echo "sing-box version 1.14.9"
    exit 0
    ;;
  check)
    exit 0
    ;;
  run)
    trap 'exit 0' TERM INT
    while true; do
      sleep 1
    done
    ;;
  *)
    exit 0
    ;;
esac
"#;
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

async fn wait_for_pid(client: &ControlClient) -> u32 {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(status) = client.status().await
            && let Some(pid) = status.sing_box_pid
        {
            return pid;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for fake sing-box pid"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn with_running_gateway<F, Fut>(
    dir: PathBuf,
    locator: SourceLocator,
    source_interval: Option<Duration>,
    test_fn: F,
) where
    F: FnOnce(ControlClient, Arc<AtomicU64>) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let sock = control_socket_path(&dir);
    let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
    let binary = write_fake_sing_box(&dir);
    let runtime_path = dir.join("config.json");
    let engine = RuntimeConfigEngine::new(
        locator,
        NetworkSettings {
            bypass_cn: false,
            ..NetworkSettings::default()
        },
        dir.clone(),
        runtime_path.clone(),
        HttpFetcher::default(),
        SingBoxValidator::new(binary.clone()),
    );
    let initial = engine.prepare_initial_detailed().await.unwrap();
    let (handle, cmd_rx) = GatewayControlHandle::new(InitialStatusConfig {
        locator: engine.locator().clone(),
        startup_source: initial.load_source,
        startup_fallback_error: initial.fallback_error,
        source_interval,
        cn_ip: InitialCnIpStatusConfig::disabled(Vec::new(), "network.bypass_cn is false"),
        sing_box: canto::control::InitialSingBoxStatusConfig::default(),
    });
    let server = bound.into_server(handle.clone());
    let (control_shutdown_tx, control_shutdown_rx) = oneshot::channel();
    let control_task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = control_shutdown_rx.await;
            })
            .await
    });

    let sighup_count = Arc::new(AtomicU64::new(0));
    let sighup_count_task = Arc::clone(&sighup_count);
    let supervisor = ProcessSupervisor::new(binary, runtime_path, dir.clone());
    let client = ControlClient::new(sock);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let supervisor_task = tokio::task::spawn_local(async move {
                supervisor
                    .run_supervised_with_control(
                        || handle.next_source_deadline(),
                        || None,
                        Some(cmd_rx),
                        |pid| handle.set_sing_box_pid(pid),
                        async |tick| match tick {
                            SupervisorTick::SourceRefresh => {
                                let Some(guard) = handle.begin_auto_refresh() else {
                                    return TickAction::Continue;
                                };
                                match execute_source_refresh(
                                    RefreshTrigger::Periodic,
                                    false,
                                    guard,
                                    &engine,
                                    &handle,
                                    |_| Ok(()),
                                )
                                .await
                                {
                                    Some(reply) => TickAction::RestartSingBox(Some(reply)),
                                    None => TickAction::Continue,
                                }
                            }
                            SupervisorTick::ManualSourceRefresh { force, guard } => {
                                match execute_source_refresh(
                                    RefreshTrigger::Manual,
                                    force,
                                    guard,
                                    &engine,
                                    &handle,
                                    |_| Ok(()),
                                )
                                .await
                                {
                                    Some(reply) => TickAction::RestartSingBox(Some(reply)),
                                    None => TickAction::Continue,
                                }
                            }
                            SupervisorTick::CnIpFileReload => {
                                sighup_count_task.fetch_add(1, Ordering::SeqCst);
                                TickAction::Continue
                            }
                            SupervisorTick::CnIpRefresh
                            | SupervisorTick::ManualCnIpRefresh { .. }
                            | SupervisorTick::ManualSingBoxUpdate { .. }
                            | SupervisorTick::ApplyStagedSingBox(_)
                            | SupervisorTick::ManualSingBoxRollback { .. } => TickAction::Continue,
                        },
                    )
                    .await
            });

            test_fn(client.clone(), sighup_count).await;

            if let Ok(Some(snap)) = client.status_if_running().await
                && let Some(pid) = snap.sing_box_pid
            {
                let _ = std::process::Command::new("kill")
                    .args(["-TERM", &pid.to_string()])
                    .status();
            }
            supervisor_task.abort();
            let _ = supervisor_task.await;
        })
        .await;

    let _ = control_shutdown_tx.send(());
    let _ = control_task.await;
    let _ = fs::remove_dir_all(&dir);
}

#[derive(Clone)]
struct RequestGate {
    gate_from_hit: u64,
    entered: Arc<Notify>,
    release_rx: watch::Receiver<bool>,
}

#[derive(Clone)]
struct MockSourceState {
    etag: String,
    body: String,
    status: StatusCode,
    hits: Arc<AtomicU64>,
    gate: Option<RequestGate>,
}

async fn start_source_server(
    state: Arc<Mutex<MockSourceState>>,
) -> (String, tokio::task::JoinHandle<()>) {
    let app = Router::new().route(
        "/source.json",
        get(move |headers: HeaderMap| {
            let state = Arc::clone(&state);
            async move {
                let (hit_num, gate) = {
                    let s = state.lock().unwrap();
                    let hit_num = s.hits.fetch_add(1, Ordering::SeqCst) + 1;
                    (hit_num, s.gate.clone())
                };
                if let Some(mut gate) = gate
                    && hit_num >= gate.gate_from_hit
                {
                    gate.entered.notify_waiters();
                    let _ = gate.release_rx.wait_for(|&released| released).await;
                }
                let snap = state.lock().unwrap().clone();
                if snap.status != StatusCode::OK {
                    return (snap.status, "upstream unavailable").into_response();
                }
                if headers
                    .get(header::IF_NONE_MATCH)
                    .and_then(|v| v.to_str().ok())
                    == Some(snap.etag.as_str())
                {
                    return (StatusCode::NOT_MODIFIED, [(header::ETAG, snap.etag)], "")
                        .into_response();
                }
                (StatusCode::OK, [(header::ETAG, snap.etag)], snap.body).into_response()
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}/source.json"), handle)
}

#[tokio::test]
async fn test_url_source_control_304_apply_singleflight_and_sighup() {
    let hits = Arc::new(AtomicU64::new(0));
    let state = Arc::new(Mutex::new(MockSourceState {
        etag: "\"v1\"".to_string(),
        body: r#"{"outbounds":[{"tag":"v1","type":"direct"}]}"#.to_string(),
        status: StatusCode::OK,
        hits: Arc::clone(&hits),
        gate: None,
    }));
    let (url, server) = start_source_server(Arc::clone(&state)).await;
    let dir = temp_dir("url_ctrl");

    with_running_gateway(
        dir,
        SourceLocator::parse(&url).unwrap(),
        Some(Duration::from_secs(3600)),
        move |client, sighup_count| async move {
            let pid1 = wait_for_pid(&client).await;

            let st = client.status().await.unwrap();
            assert_eq!(st.sing_box_pid, Some(pid1));
            assert_eq!(st.source.kind, SourceLocatorKind::Url);
            assert_eq!(st.source.startup_source, StartupLoadSource::Live);
            assert_eq!(st.source.schedule_mode, ScheduleMode::Periodic);
            assert!(st.source.next_refresh_at.is_some());

            // 304 Not Modified keeps the same sing-box PID.
            let res_304 = client.refresh_source(false).await.unwrap();
            assert_eq!(res_304.status, RefreshStatus::NotModified, "{res_304:?}");
            assert!(!res_304.restarted_sing_box);
            assert_eq!(res_304.sing_box_pid, Some(pid1));

            // Gate the next upstream fetch with a level-triggered watch channel so both
            // manual refreshes deterministically overlap with no lost wakeup.
            let entered = Arc::new(Notify::new());
            let (release_tx, release_rx) = watch::channel(false);
            let hits_before = hits.load(Ordering::SeqCst);
            {
                let mut s = state.lock().unwrap();
                s.etag = "\"v2\"".to_string();
                s.body = r#"{"outbounds":[{"tag":"v2","type":"direct"}]}"#.to_string();
                s.gate = Some(RequestGate {
                    gate_from_hit: hits_before + 1,
                    entered: Arc::clone(&entered),
                    release_rx,
                });
            }
            let c1 = client.clone();
            let c2 = client.clone();
            let entered_fut = entered.notified();
            let req1 = tokio::spawn(async move { c1.refresh_source(false).await });
            entered_fut.await;
            assert!(client.status().await.unwrap().source.in_flight);

            let req2 = tokio::spawn(async move { c2.refresh_source(false).await });
            tokio::time::sleep(Duration::from_millis(100)).await;
            {
                let mut s = state.lock().unwrap();
                s.gate = None;
            }
            let _ = release_tx.send(true);

            let r1 = req1.await.unwrap().unwrap();
            let r2 = req2.await.unwrap().unwrap();
            assert_eq!(hits.load(Ordering::SeqCst) - hits_before, 1);
            assert_eq!(r1.status, RefreshStatus::Applied, "{r1:?}");
            assert_eq!(r2.status, RefreshStatus::Applied, "{r2:?}");
            assert!(r1.restarted_sing_box);
            let pid2 = r1.sing_box_pid.unwrap();
            assert_ne!(pid2, pid1);
            assert_eq!(r2.sing_box_pid, Some(pid2));

            // SIGHUP is handled without restarting sing-box.
            let _ = std::process::Command::new("kill")
                .args(["-HUP", &std::process::id().to_string()])
                .status();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
            while sighup_count.load(Ordering::SeqCst) == 0 && tokio::time::Instant::now() < deadline
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(sighup_count.load(Ordering::SeqCst) >= 1);
            assert_eq!(client.status().await.unwrap().sing_box_pid, Some(pid2));
        },
    )
    .await;

    server.abort();
}

#[tokio::test]
async fn test_local_file_source_manual_refresh_and_error_preserves_pid() {
    let dir = temp_dir("file_ctrl");
    let source_path = dir.join("source.json");
    fs::write(
        &source_path,
        r#"{"outbounds":[{"tag":"f1","type":"direct"}]}"#,
    )
    .unwrap();

    let source_for_test = source_path.clone();
    with_running_gateway(
        dir,
        SourceLocator::File(source_path),
        None,
        move |client, _| async move {
            let pid1 = wait_for_pid(&client).await;

            let st = client.status().await.unwrap();
            assert_eq!(st.source.kind, SourceLocatorKind::File);
            assert_eq!(st.source.schedule_mode, ScheduleMode::Disabled);

            let unchanged = client.refresh_source(false).await.unwrap();
            assert_eq!(unchanged.status, RefreshStatus::Unchanged, "{unchanged:?}");
            assert_eq!(unchanged.sing_box_pid, Some(pid1));

            fs::write(
                &source_for_test,
                r#"{"outbounds":[{"tag":"f2","type":"direct"}]}"#,
            )
            .unwrap();
            let applied = client.refresh_source(false).await.unwrap();
            assert_eq!(applied.status, RefreshStatus::Applied, "{applied:?}");
            assert!(applied.restarted_sing_box);
            let pid2 = applied.sing_box_pid.unwrap();
            assert_ne!(pid2, pid1);

            fs::write(&source_for_test, "{invalid json").unwrap();
            let failed = client.refresh_source(false).await.unwrap();
            assert_eq!(failed.status, RefreshStatus::Failed, "{failed:?}");
            assert!(!failed.restarted_sing_box);
            assert_eq!(client.status().await.unwrap().sing_box_pid, Some(pid2));
        },
    )
    .await;
}

#[tokio::test]
async fn test_startup_cache_fallback_triggers_backoff_retry_and_recovers() {
    let hits = Arc::new(AtomicU64::new(0));
    let state = Arc::new(Mutex::new(MockSourceState {
        etag: "\"v1\"".to_string(),
        body: r#"{"outbounds":[{"tag":"v1","type":"direct"}]}"#.to_string(),
        status: StatusCode::OK,
        hits: Arc::clone(&hits),
        gate: None,
    }));
    let (url, server) = start_source_server(Arc::clone(&state)).await;
    let dir = temp_dir("fallback_retry");

    let binary = write_fake_sing_box(&dir);
    let seed_engine = RuntimeConfigEngine::new(
        SourceLocator::parse(&url).unwrap(),
        NetworkSettings {
            bypass_cn: false,
            ..NetworkSettings::default()
        },
        dir.clone(),
        dir.join("config.json"),
        HttpFetcher::default(),
        SingBoxValidator::new(binary),
    );
    seed_engine.prepare_initial_detailed().await.unwrap();

    // Let the startup request fail immediately (503) to trigger CacheFallback,
    // and gate the first backoff retry behind a level-triggered watch channel so
    // assertions never race against the 1s backoff timer or lose a wakeup.
    let retry_entered = Arc::new(Notify::new());
    let (retry_release_tx, retry_release_rx) = watch::channel(false);
    let hits_before_fallback = hits.load(Ordering::SeqCst);
    {
        let mut s = state.lock().unwrap();
        s.status = StatusCode::SERVICE_UNAVAILABLE;
        s.gate = Some(RequestGate {
            gate_from_hit: hits_before_fallback + 2,
            entered: Arc::clone(&retry_entered),
            release_rx: retry_release_rx,
        });
    }
    let state_for_test = Arc::clone(&state);
    with_running_gateway(
        dir,
        SourceLocator::parse(&url).unwrap(),
        Some(Duration::from_secs(1)),
        move |client, _| async move {
            let _pid1 = wait_for_pid(&client).await;
            let st_fallback = client.status().await.unwrap();
            assert_eq!(
                st_fallback.source.startup_source,
                StartupLoadSource::CacheFallback
            );
            assert_eq!(st_fallback.source.schedule_mode, ScheduleMode::BackoffRetry);
            assert_eq!(st_fallback.source.consecutive_failures, 1);

            {
                let mut s = state_for_test.lock().unwrap();
                s.status = StatusCode::OK;
                s.etag = "\"v2\"".to_string();
                s.body = r#"{"outbounds":[{"tag":"v2","type":"direct"}]}"#.to_string();
                s.gate = None;
            }
            let _ = retry_release_tx.send(true);

            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                let snap = client.status().await.unwrap();
                if snap.source.schedule_mode == ScheduleMode::Periodic
                    && snap.source.last_outcome == Some(RefreshStatus::Applied)
                {
                    assert_eq!(snap.source.consecutive_failures, 0);
                    break;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "timed out waiting for backoff retry recovery: {snap:?}"
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        },
    )
    .await;

    server.abort();
}
