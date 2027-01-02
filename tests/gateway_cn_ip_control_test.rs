#![cfg(unix)]

use axum::Router;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use canto::config::{
    HttpFetcher, NetworkSettings, RefreshStatus, RuntimeConfigEngine, SingBoxValidator,
    SourceLocator,
};
use canto::control::{
    BoundControlSocket, ControlClient, GatewayControlHandle, InitialCnIpStatusConfig,
    InitialStatusConfig, RefreshTrigger, ScheduleMode, control_socket_path, execute_cn_ip_refresh,
    execute_cn_ip_sighup_reload, execute_source_refresh,
};
use canto::network::{
    CnIpMeta, cn_ip_content_hash, cn_ip_meta_path, cn_ip_path, format_canonical_cn_ip, load_cn_ip,
    write_cn_ip_meta,
};
use canto::supervisor::{ProcessSupervisor, SupervisorTick, TickAction};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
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
        "canto_gw_cnip_{name}_{}_{}_{}",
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
  version) echo "sing-box version 1.14.9"; exit 0 ;;
  check) exit 0 ;;
  run) trap 'exit 0' TERM INT; while true; do sleep 1; done ;;
  *) exit 0 ;;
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

#[derive(Clone)]
struct RequestGate {
    gate_from_hit: u64,
    entered: Arc<Notify>,
    release_rx: watch::Receiver<bool>,
}

#[derive(Clone)]
struct MirrorState {
    etag: String,
    body: String,
    status: StatusCode,
    hits: Arc<AtomicU64>,
    gate: Option<RequestGate>,
}

async fn start_cn_ip_mirror(
    state: Arc<Mutex<MirrorState>>,
) -> (String, tokio::task::JoinHandle<()>) {
    let app = Router::new().route(
        "/cn_ip.txt",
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
                    return (snap.status, "mirror down").into_response();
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
    (format!("http://{addr}/cn_ip.txt"), handle)
}

async fn with_cn_ip_gateway<F, Fut>(
    dir: PathBuf,
    cn_ip_urls: Vec<String>,
    cn_ip_enabled: bool,
    cn_ip_interval: Option<Duration>,
    test_fn: F,
) where
    F: FnOnce(ControlClient, PathBuf, Arc<Mutex<Vec<String>>>, Arc<AtomicU64>) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let source_path = dir.join("source.json");
    fs::write(
        &source_path,
        r#"{"outbounds":[{"tag":"direct","type":"direct"}]}"#,
    )
    .unwrap();
    let binary = write_fake_sing_box(&dir);
    let runtime_path = dir.join("config.json");
    let fetcher = HttpFetcher::default();
    let engine = RuntimeConfigEngine::new(
        SourceLocator::File(source_path),
        NetworkSettings {
            bypass_cn: cn_ip_enabled,
            cn_ip_urls: cn_ip_urls.clone(),
            ..NetworkSettings::default()
        },
        dir.clone(),
        runtime_path.clone(),
        fetcher.clone(),
        SingBoxValidator::new(binary.clone()),
    );
    let initial = engine.prepare_initial_detailed().await.unwrap();
    let (cn_ip_cfg, initial_cidrs) = if cn_ip_enabled {
        let loaded = load_cn_ip(&dir, &cn_ip_urls, &fetcher).await.unwrap();
        let cfg = InitialCnIpStatusConfig {
            enabled: true,
            disabled_reason: None,
            configured_sources: cn_ip_urls.clone(),
            active_source_url: loaded.active_source_url.clone(),
            cidr_count: loaded.cidrs.len(),
            updated_at_unix: loaded.updated_at_unix,
            downloaded_on_startup: loaded.downloaded_on_startup,
            startup_note: loaded.startup_note.clone(),
            interval: cn_ip_interval,
            ipv6: canto::control::InitialCnIpv6StatusConfig::default(),
        };
        (cfg, loaded.cidrs)
    } else {
        (
            InitialCnIpStatusConfig::disabled(cn_ip_urls.clone(), "network.bypass_cn is false"),
            Vec::new(),
        )
    };

    let sock = control_socket_path(&dir);
    let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
    let (handle, cmd_rx) = GatewayControlHandle::new(InitialStatusConfig {
        locator: engine.locator().clone(),
        startup_source: initial.load_source,
        startup_fallback_error: initial.fallback_error,
        source_interval: None,
        cn_ip: cn_ip_cfg,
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

    let current_cnip = Arc::new(Mutex::new(initial_cidrs));
    let nft_apply_count = Arc::new(AtomicU64::new(0));
    let current_cnip_task = Arc::clone(&current_cnip);
    let nft_apply_task = Arc::clone(&nft_apply_count);
    let work_dir_task = dir.clone();
    let urls_task = cn_ip_urls;
    let supervisor = ProcessSupervisor::new(binary, runtime_path, dir.clone());
    let client = ControlClient::new(sock);

    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let supervisor_task = tokio::task::spawn_local(async move {
                supervisor
                    .run_supervised_with_control(
                        || handle.next_source_deadline(),
                        || handle.next_cn_ip_deadline(),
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
                            SupervisorTick::CnIpRefresh => {
                                let Some(guard) = handle.begin_auto_cn_ip_refresh() else {
                                    return TickAction::Continue;
                                };
                                let existing = current_cnip_task.lock().unwrap().clone();
                                execute_cn_ip_refresh(
                                    RefreshTrigger::Periodic,
                                    false,
                                    guard,
                                    &work_dir_task,
                                    &urls_task,
                                    &existing,
                                    &fetcher,
                                    &handle,
                                    |next| {
                                        nft_apply_task.fetch_add(1, Ordering::SeqCst);
                                        *current_cnip_task.lock().unwrap() = next.to_vec();
                                        Ok(())
                                    },
                                )
                                .await;
                                TickAction::Continue
                            }
                            SupervisorTick::ManualCnIpRefresh { force, guard } => {
                                let existing = current_cnip_task.lock().unwrap().clone();
                                execute_cn_ip_refresh(
                                    RefreshTrigger::Manual,
                                    force,
                                    guard,
                                    &work_dir_task,
                                    &urls_task,
                                    &existing,
                                    &fetcher,
                                    &handle,
                                    |next| {
                                        nft_apply_task.fetch_add(1, Ordering::SeqCst);
                                        *current_cnip_task.lock().unwrap() = next.to_vec();
                                        Ok(())
                                    },
                                )
                                .await;
                                TickAction::Continue
                            }
                            SupervisorTick::CnIpFileReload => {
                                if cn_ip_enabled {
                                    execute_cn_ip_sighup_reload(&work_dir_task, &handle, |next| {
                                        let mut cur = current_cnip_task.lock().unwrap();
                                        if *cur == next {
                                            return Ok(false);
                                        }
                                        nft_apply_task.fetch_add(1, Ordering::SeqCst);
                                        *cur = next;
                                        Ok(true)
                                    });
                                }
                                TickAction::Continue
                            }
                            SupervisorTick::ManualSingBoxUpdate { .. }
                            | SupervisorTick::ApplyStagedSingBox(_)
                            | SupervisorTick::ManualSingBoxRollback { .. } => TickAction::Continue,
                        },
                    )
                    .await
            });

            test_fn(client.clone(), dir.clone(), current_cnip, nft_apply_count).await;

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

#[tokio::test]
async fn test_cn_ip_failover_304_force_singleflight_and_backoff_via_uds() {
    let m1_hits = Arc::new(AtomicU64::new(0));
    let m2_hits = Arc::new(AtomicU64::new(0));
    let m1 = Arc::new(Mutex::new(MirrorState {
        etag: "\"m1-v1\"".to_string(),
        body: "1.1.8.0/24\n".to_string(),
        status: StatusCode::SERVICE_UNAVAILABLE,
        hits: Arc::clone(&m1_hits),
        gate: None,
    }));
    let m2 = Arc::new(Mutex::new(MirrorState {
        etag: "\"m2-v1\"".to_string(),
        body: "1.1.8.0/24\n1.1.9.0/24\n".to_string(),
        status: StatusCode::OK,
        hits: Arc::clone(&m2_hits),
        gate: None,
    }));
    let (u1, s1) = start_cn_ip_mirror(Arc::clone(&m1)).await;
    let (u2, s2) = start_cn_ip_mirror(Arc::clone(&m2)).await;
    let dir = temp_dir("uds_flow");
    fs::write(cn_ip_path(&dir), "9.9.9.0/24\n").unwrap();

    let u1_c = u1.clone();
    let u2_c = u2.clone();
    let m1_c = Arc::clone(&m1);
    let m2_c = Arc::clone(&m2);
    with_cn_ip_gateway(
        dir,
        vec![u1, u2],
        true,
        Some(Duration::from_secs(3600)),
        move |client, work_dir, _cur, nft_applies| async move {
            let pid1 = wait_for_pid(&client).await;

            // Mirror 1 returns 503 -> falls back to mirror 2 -> Applied without restarting sing-box.
            let applied = client.refresh_cn_ip(false).await.unwrap();
            assert_eq!(applied.status, RefreshStatus::Applied, "{applied:?}");
            assert!(applied.updated_nft);
            assert_eq!(applied.cidr_count, 1);
            assert_eq!(applied.active_source_url.as_deref(), Some(u2_c.as_str()));
            assert!(applied.message.contains(&u1_c), "{}", applied.message);
            assert_eq!(client.status().await.unwrap().sing_box_pid, Some(pid1));
            assert_eq!(nft_applies.load(Ordering::SeqCst), 1);

            let txt_ino = fs::metadata(cn_ip_path(&work_dir)).unwrap().ino();
            let meta_ino = fs::metadata(cn_ip_meta_path(&work_dir)).unwrap().ino();

            // Enable mirror 1 with matching merged content to verify 304/Unchanged zero-write.
            {
                let mut s = m1_c.lock().unwrap();
                s.status = StatusCode::OK;
                s.etag = "\"m1-eq\"".to_string();
                s.body = "1.1.8.0/23\n".to_string();
            }
            let unchanged = client.refresh_cn_ip(true).await.unwrap();
            assert_eq!(unchanged.status, RefreshStatus::Unchanged, "{unchanged:?}");
            assert!(!unchanged.updated_nft);
            assert_eq!(nft_applies.load(Ordering::SeqCst), 1);
            assert_eq!(fs::metadata(cn_ip_path(&work_dir)).unwrap().ino(), txt_ino);

            let meta_after_m1_ino = fs::metadata(cn_ip_meta_path(&work_dir)).unwrap().ino();
            assert_ne!(meta_after_m1_ino, meta_ino);

            // Second call returns HTTP 304 with zero disk writes.
            let not_mod = client.refresh_cn_ip(false).await.unwrap();
            assert_eq!(not_mod.status, RefreshStatus::NotModified, "{not_mod:?}");
            assert_eq!(fs::metadata(cn_ip_path(&work_dir)).unwrap().ino(), txt_ino);
            assert_eq!(
                fs::metadata(cn_ip_meta_path(&work_dir)).unwrap().ino(),
                meta_after_m1_ino
            );

            // Concurrent manual refreshes coalesce into 1 upstream fetch.
            let entered = Arc::new(Notify::new());
            let (release_tx, release_rx) = watch::channel(false);
            let hits_before = m1_hits.load(Ordering::SeqCst);
            {
                let mut s = m1_c.lock().unwrap();
                s.etag = "\"m1-v2\"".to_string();
                s.body = "2.2.2.0/24\n".to_string();
                s.gate = Some(RequestGate {
                    gate_from_hit: hits_before + 1,
                    entered: Arc::clone(&entered),
                    release_rx,
                });
            }
            let c1 = client.clone();
            let c2 = client.clone();
            let entered_fut = entered.notified();
            let req1 = tokio::spawn(async move { c1.refresh_cn_ip(false).await });
            entered_fut.await;
            assert!(client.status().await.unwrap().cn_ip.in_flight);
            let req2 = tokio::spawn(async move { c2.refresh_cn_ip(false).await });
            tokio::time::sleep(Duration::from_millis(80)).await;
            {
                let mut s = m1_c.lock().unwrap();
                s.gate = None;
            }
            let _ = release_tx.send(true);
            let r1 = req1.await.unwrap().unwrap();
            let r2 = req2.await.unwrap().unwrap();
            assert_eq!(m1_hits.load(Ordering::SeqCst) - hits_before, 1);
            assert_eq!(r1.status, RefreshStatus::Applied, "{r1:?}");
            assert_eq!(r2.status, RefreshStatus::Applied, "{r2:?}");
            assert_eq!(client.status().await.unwrap().sing_box_pid, Some(pid1));

            // Manual failure when all mirrors fail preserves state and does NOT enter backoff.
            {
                m1_c.lock().unwrap().status = StatusCode::BAD_GATEWAY;
                m2_c.lock().unwrap().status = StatusCode::BAD_GATEWAY;
            }
            let failed = client.refresh_cn_ip(false).await.unwrap();
            assert_eq!(failed.status, RefreshStatus::Failed, "{failed:?}");
            let st = client.status().await.unwrap();
            assert_eq!(st.cn_ip.schedule_mode, ScheduleMode::Periodic);
            assert_eq!(st.cn_ip.consecutive_failures, 0);
            assert_eq!(st.sing_box_pid, Some(pid1));
        },
    )
    .await;

    s1.abort();
    s2.abort();
}

#[tokio::test]
async fn test_cn_ip_disabled_returns_error_over_uds() {
    let dir = temp_dir("disabled");
    with_cn_ip_gateway(
        dir,
        Vec::new(),
        false,
        None,
        |client, work_dir, _, _| async move {
            let _pid = wait_for_pid(&client).await;
            let st = client.status().await.unwrap();
            assert!(!st.cn_ip.enabled);
            assert_eq!(st.cn_ip.schedule_mode, ScheduleMode::Disabled);
            let err = client.refresh_cn_ip(false).await.unwrap_err().to_string();
            assert!(err.contains("bypass_cn"), "{err}");
            assert!(!cn_ip_path(&work_dir).exists());
        },
    )
    .await;
}

#[tokio::test]
async fn test_cn_ip_sighup_reload_and_overdue_startup_catch_up() {
    let m_hits = Arc::new(AtomicU64::new(0));
    let mirror = Arc::new(Mutex::new(MirrorState {
        etag: "\"catchup\"".to_string(),
        body: "3.3.3.0/24\n".to_string(),
        status: StatusCode::OK,
        hits: Arc::clone(&m_hits),
        gate: None,
    }));
    let (url, server) = start_cn_ip_mirror(Arc::clone(&mirror)).await;
    let dir = temp_dir("sighup_overdue");
    let initial_cidrs = vec!["1.1.8.0/24".to_string()];
    fs::write(cn_ip_path(&dir), format_canonical_cn_ip(&initial_cidrs)).unwrap();
    write_cn_ip_meta(
        &cn_ip_meta_path(&dir),
        &CnIpMeta {
            source_url: url.clone(),
            validators: canto::config::HttpValidators {
                etag: Some("\"old\"".to_string()),
                last_modified: None,
            },
            updated_at: "2020-01-01T00:00:00Z".to_string(),
            cidr_count: 1,
            content_hash: cn_ip_content_hash(&initial_cidrs),
        },
    )
    .unwrap();

    // 1s interval with 2020 updated_at triggers overdue catch-up after min(30s, 1s) = 1s buffer.
    with_cn_ip_gateway(
        dir,
        vec![url],
        true,
        Some(Duration::from_secs(1)),
        |client, work_dir, _cur, nft_applies| async move {
            let pid1 = wait_for_pid(&client).await;
            // Startup did not block on HTTP.
            assert_eq!(m_hits.load(Ordering::SeqCst), 0);

            // Wait for background overdue catch-up to fire.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                let st = client.status().await.unwrap();
                if st.cn_ip.last_outcome == Some(RefreshStatus::Applied) {
                    assert_eq!(st.cn_ip.last_trigger, Some(RefreshTrigger::Periodic));
                    assert_eq!(st.cn_ip.cidr_count, 1);
                    break;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "timed out waiting for overdue cn_ip catch-up: {st:?}"
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }

            // SIGHUP reloads edited file without writing cn_ip.meta.json or restarting sing-box.
            let meta_ino = fs::metadata(cn_ip_meta_path(&work_dir)).unwrap().ino();
            fs::write(cn_ip_path(&work_dir), "4.4.4.0/24\n5.5.5.0/24\n").unwrap();
            let _ = std::process::Command::new("kill")
                .args(["-HUP", &std::process::id().to_string()])
                .status();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            loop {
                let st = client.status().await.unwrap();
                if st.cn_ip.last_trigger == Some(RefreshTrigger::Sighup) {
                    assert_eq!(st.cn_ip.last_outcome, Some(RefreshStatus::Applied));
                    assert_eq!(st.cn_ip.cidr_count, 2);
                    assert!(st.cn_ip.active_source_url.is_none());
                    break;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "timed out waiting for SIGHUP apply: {st:?}"
                );
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert_eq!(
                fs::metadata(cn_ip_meta_path(&work_dir)).unwrap().ino(),
                meta_ino
            );
            assert_eq!(client.status().await.unwrap().sing_box_pid, Some(pid1));

            // After manual edit + SIGHUP, refresh_cn_ip(false) ignores stale ETag due to hash drift.
            let stale_refreshed = client.refresh_cn_ip(false).await.unwrap();
            assert_eq!(
                stale_refreshed.status,
                RefreshStatus::Applied,
                "{stale_refreshed:?}"
            );
            assert_eq!(stale_refreshed.cidr_count, 1);

            // Second SIGHUP with unchanged file records Unchanged and skips nft apply.
            let applies_before = nft_applies.load(Ordering::SeqCst);
            let _ = std::process::Command::new("kill")
                .args(["-HUP", &std::process::id().to_string()])
                .status();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            loop {
                let st = client.status().await.unwrap();
                if st.cn_ip.last_outcome == Some(RefreshStatus::Unchanged) {
                    break;
                }
                assert!(tokio::time::Instant::now() < deadline);
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert_eq!(nft_applies.load(Ordering::SeqCst), applies_before);

            // Invalid /0 on SIGHUP records Failed and keeps current state.
            fs::write(cn_ip_path(&work_dir), "0.0.0.0/0\n").unwrap();
            let _ = std::process::Command::new("kill")
                .args(["-HUP", &std::process::id().to_string()])
                .status();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            loop {
                let st = client.status().await.unwrap();
                if st.cn_ip.last_outcome == Some(RefreshStatus::Failed) {
                    assert_eq!(st.cn_ip.cidr_count, 1);
                    break;
                }
                assert!(tokio::time::Instant::now() < deadline);
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert_eq!(client.status().await.unwrap().sing_box_pid, Some(pid1));
        },
    )
    .await;

    server.abort();
}
