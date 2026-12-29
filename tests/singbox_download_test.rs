use axum::Router;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use canto::singbox::{
    GitHubReleaseClient, SingBoxVersion, VersionSpec, encode_hex_lower, extract_sing_box_binary,
};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tar::{Builder, EntryType, Header};
use tokio::net::TcpListener;

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let idx = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "canto_sb_dl_{name}_{}_{}_{}",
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

fn make_singbox_tar_gz(dir_name: &str, binary_bytes: &[u8]) -> (Vec<u8>, String) {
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

        let lic = b"GPLv3";
        let mut lic_hdr = Header::new_gnu();
        lic_hdr.set_entry_type(EntryType::Regular);
        lic_hdr.set_mode(0o644);
        lic_hdr.set_size(lic.len() as u64);
        lic_hdr.set_cksum();
        builder
            .append_data(&mut lic_hdr, format!("{dir_name}/LICENSE"), &lic[..])
            .unwrap();

        let mut bin_hdr = Header::new_gnu();
        bin_hdr.set_entry_type(EntryType::Regular);
        bin_hdr.set_mode(0o755);
        bin_hdr.set_size(binary_bytes.len() as u64);
        bin_hdr.set_cksum();
        builder
            .append_data(&mut bin_hdr, format!("{dir_name}/sing-box"), binary_bytes)
            .unwrap();
        builder.finish().unwrap();
    }
    let archive = encoder.finish().unwrap();
    let digest = encode_hex_lower(&Sha256::digest(&archive));
    (archive, digest)
}

fn release_json(
    tag: &str,
    prerelease: bool,
    base_url: &str,
    assets: Vec<(&str, Option<&str>, usize)>,
) -> serde_json::Value {
    json!({
        "tag_name": tag,
        "draft": false,
        "prerelease": prerelease,
        "assets": assets.into_iter().map(|(name, digest, size)| {
            let mut obj = json!({
                "name": name,
                "browser_download_url": format!("{base_url}/official/{name}"),
                "size": size,
            });
            if let Some(d) = digest {
                obj["digest"] = json!(d);
            }
            obj
        }).collect::<Vec<_>>(),
    })
}

#[derive(Deserialize)]
struct PageQuery {
    page: Option<u32>,
}

async fn start_mock_github(
    archive: Vec<u8>,
    digest: String,
    mirror_hits: Arc<AtomicU64>,
    official_hits: Arc<AtomicU64>,
    mirror_fail_status: Option<StatusCode>,
    corrupt_mirror: bool,
    omit_digest: bool,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let base_for_routes = base_url.clone();
    let digest_str = format!("sha256:{digest}");
    let size = archive.len();
    let archive_map = Arc::new(Mutex::new(HashMap::from([(
        "sing-box-1.14.9-linux-amd64-musl.tar.gz".to_string(),
        archive.clone(),
    )])));
    let archive_official = Arc::clone(&archive_map);
    let archive_mirror = Arc::clone(&archive_map);
    let digest_c = digest_str.clone();

    let app = Router::new()
        .route(
            "/repos/SagerNet/sing-box/releases",
            get(move |Query(q): Query<PageQuery>| {
                let base_url = base_for_routes.clone();
                let digest_c = digest_c.clone();
                async move {
                    let page = q.page.unwrap_or(1);
                    let d = if omit_digest {
                        None
                    } else {
                        Some(digest_c.as_str())
                    };
                    if page == 1 {
                        // Fill page 1 with 1.15.x prerelease + stable entries to ensure
                        // pagination keeps searching and ignores 1.15.* when tracking "1.14".
                        let mut list = vec![
                            release_json("v1.15.0-beta.6", true, &base_url, vec![]),
                            release_json("v1.15.0", false, &base_url, vec![]),
                        ];
                        for i in 0..98 {
                            list.push(release_json(
                                &format!("v1.15.0-alpha.{i}"),
                                true,
                                &base_url,
                                vec![],
                            ));
                        }
                        (StatusCode::OK, axum::Json(list)).into_response()
                    } else {
                        let list = vec![
                            release_json(
                                "v1.14.10-beta.1",
                                true,
                                &base_url,
                                vec![("sing-box-1.14.10-beta.1-linux-amd64-musl.tar.gz", d, size)],
                            ),
                            release_json(
                                "v1.14.9",
                                false,
                                &base_url,
                                vec![
                                    ("sing-box-1.14.9-linux-amd64-musl.tar.gz", d, size),
                                    ("sing-box-1.14.9-linux-amd64.tar.gz", d, size),
                                ],
                            ),
                            release_json(
                                "v1.14.8",
                                false,
                                &base_url,
                                vec![("sing-box-1.14.8-linux-amd64-musl.tar.gz", d, size)],
                            ),
                        ];
                        (StatusCode::OK, axum::Json(list)).into_response()
                    }
                }
            }),
        )
        .route(
            "/repos/SagerNet/sing-box/releases/latest",
            get({
                let base_url = base_url.clone();
                let digest_c = digest_str.clone();
                move || {
                    let base_url = base_url.clone();
                    let digest_c = digest_c.clone();
                    async move {
                        let d = if omit_digest {
                            None
                        } else {
                            Some(digest_c.as_str())
                        };
                        axum::Json(release_json(
                            "v1.15.0",
                            false,
                            &base_url,
                            vec![("sing-box-1.15.0-linux-amd64-musl.tar.gz", d, size)],
                        ))
                    }
                }
            }),
        )
        .route(
            "/repos/SagerNet/sing-box/releases/tags/{tag}",
            get({
                let base_url = base_url.clone();
                let digest_c = digest_str.clone();
                move |axum::extract::Path(tag): axum::extract::Path<String>| {
                    let base_url = base_url.clone();
                    let digest_c = digest_c.clone();
                    async move {
                        let is_pre = tag.contains('-');
                        let ver = tag.trim_start_matches('v');
                        let d = if omit_digest {
                            None
                        } else {
                            Some(digest_c.as_str())
                        };
                        axum::Json(release_json(
                            &tag,
                            is_pre,
                            &base_url,
                            vec![(&format!("sing-box-{ver}-linux-amd64-musl.tar.gz"), d, size)],
                        ))
                    }
                }
            }),
        )
        .route(
            "/official/{name}",
            get(
                move |axum::extract::Path(name): axum::extract::Path<String>| {
                    let archive_official = Arc::clone(&archive_official);
                    let official_hits = Arc::clone(&official_hits);
                    async move {
                        official_hits.fetch_add(1, Ordering::SeqCst);
                        let bytes = archive_official
                            .lock()
                            .unwrap()
                            .get(&name)
                            .cloned()
                            .unwrap_or_default();
                        (StatusCode::OK, bytes).into_response()
                    }
                },
            ),
        )
        .route(
            "/mirror/{*rest}",
            get(
                move |axum::extract::Path(rest): axum::extract::Path<String>| {
                    let archive_mirror = Arc::clone(&archive_mirror);
                    let mirror_hits = Arc::clone(&mirror_hits);
                    async move {
                        mirror_hits.fetch_add(1, Ordering::SeqCst);
                        if let Some(status) = mirror_fail_status {
                            return (status, "mirror down").into_response();
                        }
                        let name = Path::new(&rest)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or_default();
                        let mut bytes = archive_mirror
                            .lock()
                            .unwrap()
                            .get(name)
                            .cloned()
                            .unwrap_or_default();
                        if corrupt_mirror {
                            bytes.push(0xFF);
                        }
                        (StatusCode::OK, bytes).into_response()
                    }
                },
            ),
        );

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (base_url, handle)
}

#[tokio::test]
async fn test_channel_pagination_latest_exact_prerelease_and_mirror_fallback() {
    let (archive, digest) = make_singbox_tar_gz("sing-box-1.14.9-linux-amd64-musl", b"bin-1.14.9");
    let mirror_hits = Arc::new(AtomicU64::new(0));
    let official_hits = Arc::new(AtomicU64::new(0));
    let (base_url, server) = start_mock_github(
        archive,
        digest.clone(),
        Arc::clone(&mirror_hits),
        Arc::clone(&official_hits),
        Some(StatusCode::BAD_GATEWAY),
        false,
        false,
    )
    .await;

    let client = GitHubReleaseClient::new(Some(&base_url)).unwrap();
    let targets = vec!["linux-amd64-musl".to_string(), "linux-amd64".to_string()];

    // "1.14" paginates past 1.15.x and picks stable 1.14.9 (not 1.14.10-beta.1 or 1.15.0).
    let ch = client
        .resolve_release(&VersionSpec::parse("1.14").unwrap(), &targets)
        .await
        .unwrap();
    assert_eq!(ch.version, SingBoxVersion::parse("1.14.9").unwrap());
    assert_eq!(ch.target, "linux-amd64-musl");
    assert_eq!(ch.sha256, digest);

    // "latest" picks 1.15.0.
    let latest = client
        .resolve_release(&VersionSpec::Latest, &targets)
        .await
        .unwrap();
    assert_eq!(latest.version, SingBoxVersion::parse("1.15.0").unwrap());

    // Exact prerelease >= 1.14.0 is permitted only when explicitly requested.
    let pre = client
        .resolve_release(&VersionSpec::parse("1.15.0-beta.6").unwrap(), &targets)
        .await
        .unwrap();
    assert_eq!(pre.version, SingBoxVersion::parse("1.15.0-beta.6").unwrap());

    // Download tries mirror first, fails with 502, then succeeds via official direct URL fallback.
    let verified = client
        .download_verified_archive(&ch, &[format!("{base_url}/mirror")])
        .await
        .unwrap();
    assert_eq!(mirror_hits.load(Ordering::SeqCst), 1);
    assert_eq!(official_hits.load(Ordering::SeqCst), 1);
    let dir = temp_dir("extract");
    let staging = dir.join("sing-box.next");
    extract_sing_box_binary(verified.path(), &staging, 1024 * 1024).unwrap();
    assert_eq!(fs::read(&staging).unwrap(), b"bin-1.14.9");
    let temp_archive_path = verified.path().to_path_buf();
    drop(verified);
    assert!(!temp_archive_path.exists());

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_missing_digest_corrupt_checksum_and_stream_size_limit_are_rejected() {
    let (archive, digest) =
        make_singbox_tar_gz("sing-box-1.14.9-linux-amd64-musl", b"payload-12345");
    let targets = vec!["linux-amd64-musl".to_string()];

    // Missing digest rejected during release resolution before any download.
    let m_hits = Arc::new(AtomicU64::new(0));
    let o_hits = Arc::new(AtomicU64::new(0));
    let (no_digest_url, s1) = start_mock_github(
        archive.clone(),
        digest.clone(),
        Arc::clone(&m_hits),
        Arc::clone(&o_hits),
        None,
        false,
        true,
    )
    .await;
    let c1 = GitHubReleaseClient::new(Some(&no_digest_url)).unwrap();
    let err = c1
        .resolve_release(&VersionSpec::parse("1.14.9").unwrap(), &targets)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("digest"), "{err}");
    assert_eq!(o_hits.load(Ordering::SeqCst), 0);
    s1.abort();

    // Corrupt mirror triggers SHA256 mismatch and falls back to official direct URL cleanly.
    let m_hits2 = Arc::new(AtomicU64::new(0));
    let o_hits2 = Arc::new(AtomicU64::new(0));
    let (corrupt_url, s2) = start_mock_github(
        archive.clone(),
        digest.clone(),
        Arc::clone(&m_hits2),
        Arc::clone(&o_hits2),
        None,
        true,
        false,
    )
    .await;
    let c2 = GitHubReleaseClient::new(Some(&corrupt_url)).unwrap();
    let rel2 = c2
        .resolve_release(&VersionSpec::parse("1.14.9").unwrap(), &targets)
        .await
        .unwrap();
    let ok = c2
        .download_verified_archive(&rel2, &[format!("{corrupt_url}/mirror")])
        .await
        .unwrap();
    assert_eq!(m_hits2.load(Ordering::SeqCst), 1);
    assert_eq!(o_hits2.load(Ordering::SeqCst), 1);
    drop(ok);

    // Wrong expected digest rejects all candidates without leaving temp archive files.
    let mut bad_rel = rel2.clone();
    bad_rel.sha256 = "0".repeat(64);
    let err = c2
        .download_verified_archive(&bad_rel, &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("SHA256 mismatch"), "{err}");

    // Oversized archive limit rejected cleanly.
    let c_small = GitHubReleaseClient::new(Some(&corrupt_url))
        .unwrap()
        .with_max_archive_bytes(16);
    assert!(
        c_small
            .resolve_release(&VersionSpec::parse("1.14.9").unwrap(), &targets)
            .await
            .is_err()
    );
    let mut rel_no_size = rel2;
    rel_no_size.size = None;
    let err = c_small
        .download_verified_archive(&rel_no_size, &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("limit"), "{err}");
    s2.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn test_offline_check_install_idempotency_config_check_rollback_and_bootstrap() {
    use canto::config::SingBoxUpdateSettings;
    use canto::singbox::{
        bootstrap_if_missing, check_sing_box, install_offline, read_sing_box_meta,
        resolve_binary_paths, rollback_offline, sing_box_meta_path,
    };
    use std::os::unix::fs::MetadataExt;

    let script_149 = br#"#!/bin/sh
case "$1" in
  version) echo "sing-box version 1.14.9"; exit 0 ;;
  check)
    if [ -f "$3" ] && grep -q "BAD_CONFIG" "$3"; then
      echo "bad config" >&2
      exit 1
    fi
    exit 0
    ;;
  *) exit 0 ;;
esac
"#;
    let script_150 = br#"#!/bin/sh
case "$1" in
  version) echo "sing-box version 1.15.0"; exit 0 ;;
  check) exit 0 ;;
  *) exit 0 ;;
esac
"#;
    let (tar_149, sha_149) = make_singbox_tar_gz("sing-box-1.14.9-linux-amd64-musl", script_149);
    let (tar_150, sha_150) = make_singbox_tar_gz("sing-box-1.15.0-linux-amd64-musl", script_150);

    let dl_hits = Arc::new(AtomicU64::new(0));
    let dl_hits_srv = Arc::clone(&dl_hits);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let b1 = base_url.clone();
    let b2 = base_url.clone();
    let b3 = base_url.clone();
    let s149 = sha_149.clone();
    let s150 = sha_150.clone();
    let sz149 = tar_149.len();
    let sz150 = tar_150.len();

    let app = Router::new()
        .route(
            "/repos/SagerNet/sing-box/releases",
            get(move || {
                let b = b1.clone();
                let s = s149.clone();
                async move {
                    axum::Json(vec![release_json(
                        "v1.14.9",
                        false,
                        &b,
                        vec![(
                            "sing-box-1.14.9-linux-amd64-musl.tar.gz",
                            Some(&format!("sha256:{s}")),
                            sz149,
                        )],
                    )])
                }
            }),
        )
        .route(
            "/repos/SagerNet/sing-box/releases/latest",
            get(move || {
                let b = b2.clone();
                let s = s150.clone();
                async move {
                    axum::Json(release_json(
                        "v1.15.0",
                        false,
                        &b,
                        vec![(
                            "sing-box-1.15.0-linux-amd64-musl.tar.gz",
                            Some(&format!("sha256:{s}")),
                            sz150,
                        )],
                    ))
                }
            }),
        )
        .route(
            "/repos/SagerNet/sing-box/releases/tags/{tag}",
            get(
                move |axum::extract::Path(tag): axum::extract::Path<String>| {
                    let b = b3.clone();
                    let s149 = sha_149.clone();
                    let s150 = sha_150.clone();
                    async move {
                        if tag == "v1.15.0" {
                            axum::Json(release_json(
                                "v1.15.0",
                                false,
                                &b,
                                vec![(
                                    "sing-box-1.15.0-linux-amd64-musl.tar.gz",
                                    Some(&format!("sha256:{s150}")),
                                    sz150,
                                )],
                            ))
                        } else {
                            axum::Json(release_json(
                                "v1.14.9",
                                false,
                                &b,
                                vec![(
                                    "sing-box-1.14.9-linux-amd64-musl.tar.gz",
                                    Some(&format!("sha256:{s149}")),
                                    sz149,
                                )],
                            ))
                        }
                    }
                },
            ),
        )
        .route(
            "/official/{name}",
            get(
                move |axum::extract::Path(name): axum::extract::Path<String>| {
                    let dl_hits_srv = Arc::clone(&dl_hits_srv);
                    let tar_149 = tar_149.clone();
                    let tar_150 = tar_150.clone();
                    async move {
                        dl_hits_srv.fetch_add(1, Ordering::SeqCst);
                        if name.contains("1.15.0") {
                            (StatusCode::OK, tar_150)
                        } else {
                            (StatusCode::OK, tar_149)
                        }
                    }
                },
            ),
        );
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dir = temp_dir("offline_ops");
    let cfg_path = dir.join("config.json");
    let paths = resolve_binary_paths(Path::new("sing-box"), &dir);
    let client = GitHubReleaseClient::new(Some(&base_url)).unwrap();
    let update_cfg = SingBoxUpdateSettings {
        version: "1.14".to_string(),
        auto_download: true,
        keep_backup: true,
        target: Some("linux-amd64-musl".to_string()),
        download_mirrors: Vec::new(),
        api_base_url: Some(base_url.clone()),
    };

    // check is pure read-only and zero disk writes.
    let report = check_sing_box(&paths, &update_cfg, None, &client)
        .await
        .unwrap();
    assert_eq!(report.target_version, "1.14.9");
    assert!(!paths.managed_path().exists());
    assert!(!sing_box_meta_path(&dir).exists());
    assert_eq!(dl_hits.load(Ordering::SeqCst), 0);

    // Bootstrap downloads only when binary is missing.
    let nonexistent_paths = resolve_binary_paths(&dir.join("bin").join("sing-box"), &dir);
    let boot = bootstrap_if_missing(&nonexistent_paths, &update_cfg, &dir, &client)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(boot.current_version, "1.14.9");
    assert_eq!(dl_hits.load(Ordering::SeqCst), 1);
    let meta = read_sing_box_meta(&sing_box_meta_path(&dir)).unwrap();
    assert_eq!(meta.last_operation, "bootstrap");
    assert_eq!(meta.version, "1.14.9");

    // Existing binary is NEVER silently upgraded on bootstrap even when target is "latest".
    let latest_cfg = SingBoxUpdateSettings {
        version: "latest".to_string(),
        ..update_cfg.clone()
    };
    assert!(
        bootstrap_if_missing(&nonexistent_paths, &latest_cfg, &dir, &client)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(dl_hits.load(Ordering::SeqCst), 1);

    // Same-version install without --force returns up_to_date with zero download and same inode.
    let ino_before = fs::metadata(nonexistent_paths.managed_path())
        .unwrap()
        .ino();
    let up_to_date = install_offline(
        &nonexistent_paths,
        &update_cfg,
        &dir,
        &cfg_path,
        None,
        false,
        false,
        &client,
    )
    .await
    .unwrap();
    assert!(up_to_date.up_to_date);
    assert_eq!(dl_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        fs::metadata(nonexistent_paths.managed_path())
            .unwrap()
            .ino(),
        ino_before
    );

    // Invalid existing config rejects install unless --skip-config-check is passed.
    fs::write(&cfg_path, "BAD_CONFIG").unwrap();
    assert!(
        install_offline(
            &nonexistent_paths,
            &update_cfg,
            &dir,
            &cfg_path,
            None,
            true,
            false,
            &client,
        )
        .await
        .is_err()
    );
    assert!(!nonexistent_paths.staging_path().unwrap().exists());
    let forced = install_offline(
        &nonexistent_paths,
        &update_cfg,
        &dir,
        &cfg_path,
        None,
        true,
        true,
        &client,
    )
    .await
    .unwrap();
    assert!(!forced.up_to_date);
    assert!(forced.backup_path.is_some());

    // Upgrade to 1.15.0 with valid config keeps 1.14.9 backup, then rollback restores 1.14.9
    // and removes .prev so a second rollback fails.
    fs::write(&cfg_path, "{}").unwrap();
    let up = install_offline(
        &nonexistent_paths,
        &update_cfg,
        &dir,
        &cfg_path,
        Some("1.15.0"),
        false,
        false,
        &client,
    )
    .await
    .unwrap();
    assert_eq!(up.current_version, "1.15.0");
    assert!(nonexistent_paths.backup_path().unwrap().exists());

    let rb = rollback_offline(&nonexistent_paths, &dir, &cfg_path).unwrap();
    assert_eq!(rb.restored_version, "1.14.9");
    assert!(!nonexistent_paths.backup_path().unwrap().exists());
    assert_eq!(
        read_sing_box_meta(&sing_box_meta_path(&dir))
            .unwrap()
            .last_operation,
        "rollback"
    );
    assert!(matches!(
        rollback_offline(&nonexistent_paths, &dir, &cfg_path),
        Err(canto::CantoError::NotFound(_))
    ));

    // keep_backup = false cleans up a stale pre-existing .prev on offline install.
    fs::write(nonexistent_paths.backup_path().unwrap(), b"stale-backup").unwrap();
    let no_backup_cfg = SingBoxUpdateSettings {
        keep_backup: false,
        ..update_cfg.clone()
    };
    let res_no_backup = install_offline(
        &nonexistent_paths,
        &no_backup_cfg,
        &dir,
        &cfg_path,
        Some("1.15.0"),
        false,
        false,
        &client,
    )
    .await
    .unwrap();
    assert_eq!(res_no_backup.current_version, "1.15.0");
    assert!(!nonexistent_paths.backup_path().unwrap().exists());

    // Non-executable existing binary fails bootstrap without being overwritten.
    let perm_bin = dir.join("perm-sing-box");
    fs::write(&perm_bin, b"not-executable").unwrap();
    let perm_paths = resolve_binary_paths(&perm_bin, &dir);
    let perm_err = bootstrap_if_missing(&perm_paths, &update_cfg, &dir, &client)
        .await
        .unwrap_err();
    assert!(
        matches!(perm_err, canto::CantoError::Process(_)),
        "{perm_err:?}"
    );
    assert_eq!(fs::read(&perm_bin).unwrap(), b"not-executable");

    // SHA256 mismatch via install_offline rejects without touching target or leaving temp files.
    let mut bad_cfg = update_cfg.clone();
    bad_cfg.version = "1.14.9".to_string();
    let bad_target = dir.join("untouched-sing-box");
    let bad_paths = resolve_binary_paths(&bad_target, &dir);
    let (bad_archive, _) = make_singbox_tar_gz("sing-box-1.14.9-linux-amd64-musl", b"tampered");
    let mh = Arc::new(AtomicU64::new(0));
    let oh = Arc::new(AtomicU64::new(0));
    let (bad_url, bad_srv) =
        start_mock_github(bad_archive, "f".repeat(64), mh, oh, None, false, false).await;
    let bad_client = GitHubReleaseClient::new(Some(&bad_url)).unwrap();
    assert!(
        install_offline(
            &bad_paths,
            &bad_cfg,
            &dir,
            &cfg_path,
            None,
            false,
            true,
            &bad_client,
        )
        .await
        .is_err()
    );
    assert!(!bad_target.exists());
    assert!(!bad_paths.staging_path().unwrap().exists());
    bad_srv.abort();

    // Active canto.sock refuses `canto singbox install` via CLI handler.
    let sock_path = canto::control::control_socket_path(&dir);
    let bound = canto::control::BoundControlSocket::bind(sock_path)
        .await
        .unwrap();
    let mut settings = canto::Settings::default();
    settings.canto.work_dir = dir.clone();
    let mut gateway = canto::GatewayConfig::default_for_work_dir(&dir);
    gateway.singbox.binary = dir.join("cli-sing-box");
    gateway.singbox.update = update_cfg;
    canto::config::save_gateway_config(&dir, &gateway).unwrap();
    let conflict_err = canto::cli::handle_singbox(
        canto::cli::SingboxCommands::Install {
            version: None,
            force: false,
            skip_config_check: true,
        },
        settings,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(conflict_err, canto::CantoError::Conflict(_)),
        "{conflict_err:?}"
    );
    drop(bound);

    server.abort();
    let _ = fs::remove_dir_all(&dir);
}
