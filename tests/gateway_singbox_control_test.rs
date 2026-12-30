#![cfg(unix)]

use axum::Router;
use axum::extract::Path as AxumPath;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use canto::CantoError;
use canto::config::{
    HttpFetcher, NetworkSettings, RuntimeConfigEngine, SingBoxUpdateSettings, SingBoxValidator,
    SourceLocator,
};
use canto::control::{
    BoundControlSocket, ControlClient, GatewayControlHandle, InitialCnIpStatusConfig,
    InitialSingBoxStatusConfig, InitialStatusConfig, SingBoxOperation, SingBoxUpdateStatus,
    control_socket_path, spawn_sing_box_update_staging,
};
use canto::singbox::{
    GitHubReleaseClient, encode_hex_lower, probe_version_label, read_sing_box_meta,
    resolve_binary_paths, sing_box_meta_path,
};
use canto::supervisor::{BinarySwitchPlan, ProcessSupervisor, SupervisorTick, TickAction};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tar::{Builder, EntryType, Header};
use tokio::net::TcpListener;
use tokio::sync::{Notify, oneshot, watch};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let idx = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "canto_gw_sb_{name}_{}_{}_{}",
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
  check) exit 0 ;;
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

fn write_binary(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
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

#[derive(Clone)]
struct DownloadGate {
    entered: Arc<Notify>,
    release_rx: watch::Receiver<bool>,
}

type ArchiveMap = HashMap<String, (Vec<u8>, String)>;
type SharedGate = Arc<Mutex<Option<DownloadGate>>>;

struct MockReleaseServer {
    api_hits: Arc<AtomicU64>,
    dl_hits: Arc<AtomicU64>,
    archives: Arc<Mutex<ArchiveMap>>,
    gate: SharedGate,
}

async fn start_mock_releases(
    initial_archives: ArchiveMap,
) -> (
    String,
    Arc<AtomicU64>,
    Arc<AtomicU64>,
    SharedGate,
    tokio::task::JoinHandle<()>,
) {
    let api_hits = Arc::new(AtomicU64::new(0));
    let dl_hits = Arc::new(AtomicU64::new(0));
    let gate: Arc<Mutex<Option<DownloadGate>>> = Arc::new(Mutex::new(None));
    let state = Arc::new(MockReleaseServer {
        api_hits: Arc::clone(&api_hits),
        dl_hits: Arc::clone(&dl_hits),
        archives: Arc::new(Mutex::new(initial_archives)),
        gate: Arc::clone(&gate),
    });

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let base_tags = base_url.clone();
    let base_list = base_url.clone();
    let st_list = Arc::clone(&state);
    let st_tags = Arc::clone(&state);
    let st_dl = Arc::clone(&state);

    let app = Router::new()
        .route(
            "/repos/SagerNet/sing-box/releases",
            get(move || {
                let st = Arc::clone(&st_list);
                let base = base_list.clone();
                async move {
                    st.api_hits.fetch_add(1, Ordering::SeqCst);
                    let list = st
                        .archives
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|(ver, (bytes, sha))| {
                            let name = format!("sing-box-{ver}-linux-amd64-musl.tar.gz");
                            json!({
                                "tag_name": format!("v{ver}"),
                                "draft": false,
                                "prerelease": false,
                                "assets": [{
                                    "name": name,
                                    "browser_download_url": format!("{base}/official/{name}"),
                                    "digest": format!("sha256:{sha}"),
                                    "size": bytes.len(),
                                }]
                            })
                        })
                        .collect::<Vec<_>>();
                    axum::Json(list)
                }
            }),
        )
        .route(
            "/repos/SagerNet/sing-box/releases/tags/{tag}",
            get(move |AxumPath(tag): AxumPath<String>| {
                let st = Arc::clone(&st_tags);
                let base = base_tags.clone();
                async move {
                    st.api_hits.fetch_add(1, Ordering::SeqCst);
                    let ver = tag.trim_start_matches('v').to_string();
                    let entry = st.archives.lock().unwrap().get(&ver).cloned();
                    match entry {
                        Some((bytes, sha)) => {
                            let name = format!("sing-box-{ver}-linux-amd64-musl.tar.gz");
                            (
                                StatusCode::OK,
                                axum::Json(json!({
                                    "tag_name": tag,
                                    "draft": false,
                                    "prerelease": false,
                                    "assets": [{
                                        "name": name,
                                        "browser_download_url": format!("{base}/official/{name}"),
                                        "digest": format!("sha256:{sha}"),
                                        "size": bytes.len(),
                                    }]
                                })),
                            )
                                .into_response()
                        }
                        None => (StatusCode::NOT_FOUND, "not found").into_response(),
                    }
                }
            }),
        )
        .route(
            "/official/{name}",
            get(move |AxumPath(name): AxumPath<String>| {
                let st = Arc::clone(&st_dl);
                async move {
                    st.dl_hits.fetch_add(1, Ordering::SeqCst);
                    let active_gate = st.gate.lock().unwrap().clone();
                    if let Some(mut g) = active_gate {
                        g.entered.notify_waiters();
                        let _ = g.release_rx.wait_for(|&released| released).await;
                    }
                    let ver = name
                        .strip_prefix("sing-box-")
                        .and_then(|s| s.strip_suffix("-linux-amd64-musl.tar.gz"))
                        .unwrap_or_default()
                        .to_string();
                    let bytes = st
                        .archives
                        .lock()
                        .unwrap()
                        .get(&ver)
                        .map(|(b, _)| b.clone())
                        .unwrap_or_default();
                    (StatusCode::OK, bytes).into_response()
                }
            }),
        );

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (base_url, api_hits, dl_hits, gate, handle)
}

async fn wait_for_pid(client: &ControlClient) -> u32 {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(st) = client.status().await
            && let Some(pid) = st.sing_box_pid
        {
            return pid;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for sing-box pid"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn with_singbox_gateway<F, Fut>(
    dir: PathBuf,
    update_cfg: SingBoxUpdateSettings,
    health_window: Duration,
    test_fn: F,
) where
    F: FnOnce(ControlClient, PathBuf) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let bin_path = dir.join("bin").join("sing-box");
    write_binary(&bin_path, &script_healthy("1.14.8"));
    let source_path = dir.join("source.json");
    fs::write(
        &source_path,
        r#"{"outbounds":[{"tag":"direct","type":"direct"}]}"#,
    )
    .unwrap();
    let runtime_path = dir.join("config.json");
    let binary_paths = resolve_binary_paths(Path::new("sing-box"), &dir);

    let engine = RuntimeConfigEngine::new(
        SourceLocator::File(source_path),
        NetworkSettings {
            bypass_cn: false,
            ..NetworkSettings::default()
        },
        dir.clone(),
        runtime_path.clone(),
        HttpFetcher::default(),
        SingBoxValidator::from_paths(binary_paths.clone()),
    );
    let initial = engine.prepare_initial_detailed().await.unwrap();
    let supervisor =
        ProcessSupervisor::new(PathBuf::from("sing-box"), runtime_path.clone(), dir.clone())
            .with_health_window(health_window);
    let probe = supervisor.verify_binary().unwrap();
    let sing_box_initial = InitialSingBoxStatusConfig::from_local(
        &binary_paths,
        &update_cfg,
        &dir,
        Some(probe_version_label(&probe)),
    );

    let sock = control_socket_path(&dir);
    let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
    let (handle, cmd_rx) = GatewayControlHandle::new(InitialStatusConfig {
        locator: engine.locator().clone(),
        startup_source: initial.load_source,
        startup_fallback_error: initial.fallback_error,
        source_interval: None,
        cn_ip: InitialCnIpStatusConfig::disabled(Vec::new(), "network.bypass_cn is false"),
        sing_box: sing_box_initial,
    });
    let server = bound.into_server(handle.clone());
    let (ctrl_stop_tx, ctrl_stop_rx) = oneshot::channel();
    let ctrl_task = tokio::spawn(async move {
        server
            .run_with_signal(async {
                let _ = ctrl_stop_rx.await;
            })
            .await
    });

    let (staging_stop_tx, staging_stop_rx) = watch::channel(false);
    let client = ControlClient::new(sock);
    let work_dir_t = dir.clone();
    let cfg_path_t = runtime_path;
    let update_cfg_t = update_cfg;
    let bp_t = binary_paths;
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut active_staging: Option<tokio::task::JoinHandle<()>> = None;
            let supervisor_task = tokio::task::spawn_local(async move {
                supervisor
                    .run_supervised_with_control(
                        || None,
                        || None,
                        Some(cmd_rx),
                        |pid| handle.set_sing_box_pid(pid),
                        async |tick| match tick {
                            SupervisorTick::ManualSingBoxUpdate {
                                version,
                                force,
                                guard,
                            } => {
                                let gh =
                                    GitHubReleaseClient::new(update_cfg_t.api_base_url.as_deref())
                                        .unwrap();
                                active_staging = Some(spawn_sing_box_update_staging(
                                    bp_t.clone(),
                                    update_cfg_t.clone(),
                                    cfg_path_t.clone(),
                                    version,
                                    force,
                                    gh,
                                    handle.clone(),
                                    guard,
                                    staging_stop_rx.clone(),
                                ));
                                TickAction::Continue
                            }
                            SupervisorTick::ApplyStagedSingBox(switch) => {
                                TickAction::SwitchSingBoxBinary(Box::new(
                                    BinarySwitchPlan::for_update(
                                        *switch,
                                        bp_t.clone(),
                                        work_dir_t.clone(),
                                        cfg_path_t.clone(),
                                        update_cfg_t.keep_backup,
                                        handle.clone(),
                                    ),
                                ))
                            }
                            SupervisorTick::ManualSingBoxRollback { guard } => {
                                TickAction::SwitchSingBoxBinary(Box::new(
                                    BinarySwitchPlan::for_rollback(
                                        guard,
                                        bp_t.clone(),
                                        work_dir_t.clone(),
                                        cfg_path_t.clone(),
                                        update_cfg_t.keep_backup,
                                        handle.clone(),
                                    ),
                                ))
                            }
                            _ => TickAction::Continue,
                        },
                    )
                    .await
            });

            test_fn(client.clone(), dir.clone()).await;

            let _ = staging_stop_tx.send(true);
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

    let _ = ctrl_stop_tx.send(());
    let _ = ctrl_task.await;
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_two_phase_online_update_nonblocking_conflict_idempotent_and_force() {
    let mut map = HashMap::new();
    map.insert(
        "1.14.9".to_string(),
        make_tar_gz(
            "sing-box-1.14.9-linux-amd64-musl",
            &script_healthy("1.14.9"),
        ),
    );
    let (base_url, api_hits, dl_hits, gate, server) = start_mock_releases(map).await;

    let dir = temp_dir("two_phase");
    let update_cfg = SingBoxUpdateSettings {
        version: "1.14".to_string(),
        auto_download: false,
        keep_backup: false,
        target: Some("linux-amd64-musl".to_string()),
        download_mirrors: Vec::new(),
        api_base_url: Some(base_url),
    };

    with_singbox_gateway(
        dir,
        update_cfg,
        Duration::from_millis(500),
        move |client, work_dir| async move {
            let pid1 = wait_for_pid(&client).await;
            // Status makes zero GitHub API requests.
            let st0 = client.status().await.unwrap();
            assert_eq!(st0.sing_box.installed_version.as_deref(), Some("1.14.8"));
            assert_eq!(api_hits.load(Ordering::SeqCst), 0);

            // Gate download in Phase 1 and verify status responds immediately while pid1 stays alive.
            let entered = Arc::new(Notify::new());
            let (release_tx, release_rx) = watch::channel(false);
            *gate.lock().unwrap() = Some(DownloadGate {
                entered: Arc::clone(&entered),
                release_rx,
            });

            let c1 = client.clone();
            let entered_fut = entered.notified();
            let up_task = tokio::spawn(async move { c1.update_sing_box(None, false).await });
            entered_fut.await;

            let st_mid = tokio::time::timeout(Duration::from_millis(500), client.status())
                .await
                .expect("status must not block during Phase 1 download")
                .unwrap();
            assert!(st_mid.sing_box.in_flight);
            assert_eq!(st_mid.sing_box_pid, Some(pid1));
            assert!(matches!(
                client.update_sing_box(None, true).await,
                Err(CantoError::Conflict(_))
            ));

            *gate.lock().unwrap() = None;
            let _ = release_tx.send(true);
            let res = up_task.await.unwrap().unwrap();
            assert_eq!(res.status, SingBoxUpdateStatus::Applied, "{res:?}");
            assert_eq!(res.previous_version.as_deref(), Some("1.14.8"));
            assert_eq!(res.current_version.as_deref(), Some("1.14.9"));
            assert!(res.restarted_sing_box);
            let pid2 = res.sing_box_pid.unwrap();
            assert_ne!(pid2, pid1);

            // keep_backup = false cleans up .prev after healthy switch.
            assert!(!work_dir.join("bin").join("sing-box.prev").exists());
            let meta = read_sing_box_meta(&sing_box_meta_path(&work_dir)).unwrap();
            assert_eq!(meta.version, "1.14.9");
            assert_eq!(meta.last_operation, "update");

            // Same version without --force returns up_to_date with zero download and same PID/inode.
            let dl_before = dl_hits.load(Ordering::SeqCst);
            let bin_ino = fs::metadata(work_dir.join("bin").join("sing-box"))
                .unwrap()
                .ino();
            let up2 = client.update_sing_box(None, false).await.unwrap();
            assert_eq!(up2.status, SingBoxUpdateStatus::UpToDate, "{up2:?}");
            assert!(!up2.restarted_sing_box);
            assert_eq!(up2.sing_box_pid, Some(pid2));
            assert_eq!(dl_hits.load(Ordering::SeqCst), dl_before);
            assert_eq!(
                fs::metadata(work_dir.join("bin").join("sing-box"))
                    .unwrap()
                    .ino(),
                bin_ino
            );

            // --force re-downloads and swaps even on the same version.
            let forced = client.update_sing_box(None, true).await.unwrap();
            assert_eq!(forced.status, SingBoxUpdateStatus::Applied, "{forced:?}");
            assert!(forced.restarted_sing_box);
            assert_eq!(dl_hits.load(Ordering::SeqCst), dl_before + 1);
        },
    )
    .await;

    server.abort();
}

#[tokio::test]
async fn test_health_window_crash_rolls_back_automatically_without_writing_meta() {
    let mut map = HashMap::new();
    map.insert(
        "1.14.9".to_string(),
        make_tar_gz(
            "sing-box-1.14.9-linux-amd64-musl",
            &script_crash_on_run("1.14.9"),
        ),
    );
    let (base_url, _api_hits, _dl_hits, _gate, server) = start_mock_releases(map).await;

    let dir = temp_dir("auto_rollback");
    // Pre-create a saved 1.14.7 backup to verify a failed online update preserves it intact.
    let prev_backup = dir.join("bin").join("sing-box.prev");
    write_binary(&prev_backup, &script_healthy("1.14.7"));
    let update_cfg = SingBoxUpdateSettings {
        version: "1.14".to_string(),
        auto_download: false,
        keep_backup: true,
        target: Some("linux-amd64-musl".to_string()),
        download_mirrors: Vec::new(),
        api_base_url: Some(base_url),
    };

    with_singbox_gateway(
        dir,
        update_cfg,
        Duration::from_secs(2),
        move |client, work_dir| async move {
            let _pid1 = wait_for_pid(&client).await;
            let res = client.update_sing_box(None, false).await.unwrap();
            assert_eq!(res.status, SingBoxUpdateStatus::RolledBack, "{res:?}");
            assert_eq!(res.current_version.as_deref(), Some("1.14.8"));
            assert_eq!(res.target_version.as_deref(), Some("1.14.9"));
            let restored_pid = res.sing_box_pid.unwrap();

            // Restored last-good binary stays running, sing-box.meta.json was NOT rewritten,
            // and the pre-existing 1.14.7 backup was NOT clobbered.
            assert!(!sing_box_meta_path(&work_dir).exists());
            assert!(!work_dir.join("bin").join("sing-box.rollback-old").exists());
            let prev_content =
                fs::read_to_string(work_dir.join("bin").join("sing-box.prev")).unwrap();
            assert!(prev_content.contains("1.14.7"), "{prev_content}");
            let st = client.status().await.unwrap();
            assert_eq!(st.sing_box_pid, Some(restored_pid));
            assert_eq!(st.sing_box.installed_version.as_deref(), Some("1.14.8"));
            assert_eq!(
                st.sing_box.last_outcome,
                Some(SingBoxUpdateStatus::RolledBack)
            );
            assert_eq!(st.sing_box.last_operation, Some(SingBoxOperation::Update));
            let bin_content = fs::read_to_string(work_dir.join("bin").join("sing-box")).unwrap();
            assert!(bin_content.contains("1.14.8"), "{bin_content}");
        },
    )
    .await;

    server.abort();
}

#[tokio::test]
async fn test_keep_backup_and_online_rollback_cleans_backup_and_prevents_loop() {
    let mut map = HashMap::new();
    map.insert(
        "1.14.9".to_string(),
        make_tar_gz(
            "sing-box-1.14.9-linux-amd64-musl",
            &script_healthy("1.14.9"),
        ),
    );
    let (base_url, _api_hits, _dl_hits, _gate, server) = start_mock_releases(map).await;

    let dir = temp_dir("online_rollback");
    let update_cfg = SingBoxUpdateSettings {
        version: "1.14".to_string(),
        auto_download: false,
        keep_backup: true,
        target: Some("linux-amd64-musl".to_string()),
        download_mirrors: Vec::new(),
        api_base_url: Some(base_url),
    };

    with_singbox_gateway(
        dir,
        update_cfg,
        Duration::from_millis(500),
        move |client, work_dir| async move {
            let _pid1 = wait_for_pid(&client).await;
            let up = client.update_sing_box(None, false).await.unwrap();
            assert_eq!(up.status, SingBoxUpdateStatus::Applied, "{up:?}");
            assert!(work_dir.join("bin").join("sing-box.prev").exists());
            let st_after_up = client.status().await.unwrap();
            assert!(st_after_up.sing_box.has_backup);
            assert_eq!(
                st_after_up.sing_box.backup_version.as_deref(),
                Some("1.14.8")
            );

            let rb = client.rollback_sing_box().await.unwrap();
            assert_eq!(rb.status, SingBoxUpdateStatus::Applied, "{rb:?}");
            assert_eq!(rb.current_version.as_deref(), Some("1.14.8"));
            assert!(!work_dir.join("bin").join("sing-box.prev").exists());
            assert!(!work_dir.join("bin").join("sing-box.rollback-old").exists());

            let st_after_rb = client.status().await.unwrap();
            assert!(!st_after_rb.sing_box.has_backup);
            assert!(st_after_rb.sing_box.backup_version.is_none());
            assert_eq!(
                st_after_rb.sing_box.last_operation,
                Some(SingBoxOperation::Rollback)
            );

            // Second rollback fails because the broken/rolled-back target was removed.
            let rb2 = client.rollback_sing_box().await.unwrap();
            assert_eq!(rb2.status, SingBoxUpdateStatus::Failed, "{rb2:?}");
        },
    )
    .await;

    server.abort();
}

#[tokio::test]
async fn test_phase1_staging_cancellation_cleans_slot_and_temp_files() {
    let mut map = HashMap::new();
    map.insert(
        "1.14.9".to_string(),
        make_tar_gz(
            "sing-box-1.14.9-linux-amd64-musl",
            &script_healthy("1.14.9"),
        ),
    );
    let (base_url, _api_hits, _dl_hits, gate, server) = start_mock_releases(map).await;
    let dir = temp_dir("phase1_cancel");
    let bin_path = dir.join("bin").join("sing-box");
    write_binary(&bin_path, &script_healthy("1.14.8"));
    let cfg_path = dir.join("config.json");
    fs::write(&cfg_path, "{}").unwrap();
    let binary_paths = resolve_binary_paths(Path::new("sing-box"), &dir);

    let (handle, mut cmd_rx) = GatewayControlHandle::new(InitialStatusConfig {
        locator: SourceLocator::File(dir.join("source.json")),
        startup_source: canto::config::StartupLoadSource::File,
        startup_fallback_error: None,
        source_interval: None,
        cn_ip: InitialCnIpStatusConfig::disabled(Vec::new(), "disabled"),
        sing_box: InitialSingBoxStatusConfig::default(),
    });
    let update_cfg = SingBoxUpdateSettings {
        version: "1.14".to_string(),
        auto_download: false,
        keep_backup: false,
        target: Some("linux-amd64-musl".to_string()),
        download_mirrors: Vec::new(),
        api_base_url: Some(base_url.clone()),
    };

    let entered = Arc::new(Notify::new());
    let (_release_tx, release_rx) = watch::channel(false);
    *gate.lock().unwrap() = Some(DownloadGate {
        entered: Arc::clone(&entered),
        release_rx,
    });

    let (stop_tx, stop_rx) = watch::channel(false);
    let h_req = handle.clone();
    let req_task = tokio::spawn(async move { h_req.update_sing_box(None, false).await });
    let canto::control::GatewayCommand::UpdateSingBox {
        version,
        force,
        guard,
    } = cmd_rx.recv().await.unwrap()
    else {
        panic!("expected UpdateSingBox");
    };

    let gh = GitHubReleaseClient::new(Some(&base_url)).unwrap();
    let entered_fut = entered.notified();
    let staging_task = spawn_sing_box_update_staging(
        binary_paths.clone(),
        update_cfg,
        cfg_path,
        version,
        force,
        gh,
        handle.clone(),
        guard,
        stop_rx,
    );
    entered_fut.await;
    assert!(handle.snapshot().sing_box.in_flight);

    // Cancel shutdown signal immediately aborts staging and drops guards.
    let _ = stop_tx.send(true);
    staging_task.await.unwrap();
    let err = req_task.await.unwrap().unwrap_err();
    assert!(matches!(err, CantoError::Process(_)), "{err:?}");
    assert!(!handle.snapshot().sing_box.in_flight);
    assert!(!binary_paths.staging_path().unwrap().exists());
    assert!(!binary_paths.backup_path().unwrap().exists());

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}
