use std::fs;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

use crate::config::SingBoxUpdateSettings;
use crate::config::validator::{ConfigValidator, SingBoxValidator};
use crate::error::{CantoError, Result};
use crate::singbox::archive::{
    MAX_EXTRACTED_BINARY_BYTES, TempFileGuard, extract_sing_box_binary_guarded,
};
use crate::singbox::github::{GitHubReleaseClient, ResolvedRelease};
use crate::singbox::platform::detect_asset_targets;
use crate::singbox::version::{BinaryProbe, VersionSpec};
use crate::singbox::{
    SingBoxBinaryPaths, SingBoxMeta, probe_binary_version, probe_optional_binary,
    read_sing_box_meta, sing_box_meta_path, write_sing_box_meta,
};
use crate::time::now_rfc3339;

/// Staged `<binary>.next` ready for atomic swap after checksum verification, extraction,
/// `<staging> version`, and optional `<staging> check -c <config_path>`.
#[derive(Debug)]
pub struct StagedSingBox {
    guard: TempFileGuard,
    pub release: ResolvedRelease,
    pub previous_version: Option<String>,
    pub config_fingerprint: Option<Vec<u8>>,
}

impl StagedSingBox {
    pub fn staging_path(&self) -> &Path {
        self.guard.path()
    }

    pub fn disarm(&mut self) {
        self.guard.disarm();
    }
}

#[derive(Debug)]
pub enum StageOutcome {
    UpToDate {
        version: String,
        binary_path: PathBuf,
    },
    Staged(Box<StagedSingBox>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingBoxCheckReport {
    pub binary_path: String,
    pub managed: bool,
    pub installed_version: Option<String>,
    pub version_spec: String,
    pub target_version: String,
    pub asset_target: String,
    pub asset_name: String,
    pub up_to_date: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingBoxInstallOutcome {
    pub up_to_date: bool,
    pub binary_path: PathBuf,
    pub previous_version: Option<String>,
    pub current_version: String,
    pub asset_target: String,
    pub backup_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingBoxRollbackOutcome {
    pub binary_path: PathBuf,
    pub previous_version: Option<String>,
    pub restored_version: String,
}

/// Resolves the effective version spec (CLI override or `[singbox.update].version`).
pub fn resolve_version_spec(
    update_cfg: &SingBoxUpdateSettings,
    override_version: Option<&str>,
) -> Result<VersionSpec> {
    let raw = override_version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&update_cfg.version);
    VersionSpec::parse(raw)
}

/// Reads the raw bytes of `config_path` (if present) so Phase 2 can detect config drift.
pub fn read_config_fingerprint(config_path: &Path) -> Option<Vec<u8>> {
    if !config_path.is_file() {
        return None;
    }
    fs::read(config_path).ok()
}

/// Pure read-only check comparing the local binary version with the matching upstream release.
/// Performs zero disk writes and never downloads archive bytes.
pub async fn check_sing_box(
    paths: &SingBoxBinaryPaths,
    update_cfg: &SingBoxUpdateSettings,
    version_override: Option<&str>,
    client: &GitHubReleaseClient,
) -> Result<SingBoxCheckReport> {
    let spec = resolve_version_spec(update_cfg, version_override)?;
    let targets = detect_asset_targets(update_cfg.target.as_deref())?;
    let release = client.resolve_release(&spec, &targets).await?;

    let effective = paths.effective_binary();
    let probe = probe_binary_version(&effective).ok();
    let installed_version = probe.as_ref().map(probe_version_label);
    let up_to_date = probe
        .as_ref()
        .and_then(|p| p.parsed_version.as_ref())
        .is_some_and(|v| v == &release.version);

    Ok(SingBoxCheckReport {
        binary_path: paths.display_effective_binary(),
        managed: paths.is_using_managed(),
        installed_version,
        version_spec: spec.to_string(),
        target_version: release.version.to_string(),
        asset_target: release.target,
        asset_name: release.asset_name,
        up_to_date,
    })
}

/// Phase 1: resolves the target release, skips download if already `up_to_date` (unless `force`),
/// streams and SHA256-verifies the archive into `std::env::temp_dir()`, extracts `sing-box` into
/// `<binary>.next`, and validates `<staging> version` (plus `<staging> check -c <config_path>`
/// when requested).
pub async fn stage_release_binary(
    paths: &SingBoxBinaryPaths,
    update_cfg: &SingBoxUpdateSettings,
    version_override: Option<&str>,
    force: bool,
    config_check_path: Option<&Path>,
    client: &GitHubReleaseClient,
) -> Result<StageOutcome> {
    let spec = resolve_version_spec(update_cfg, version_override)?;
    let targets = detect_asset_targets(update_cfg.target.as_deref())?;
    let release = client.resolve_release(&spec, &targets).await?;

    let current_probe = probe_current_for_idempotency(paths);
    let previous_version = current_probe.as_ref().map(probe_version_label);

    if !force
        && let Some(ref probe) = current_probe
        && let Some(ref installed) = probe.parsed_version
        && installed == &release.version
    {
        return Ok(StageOutcome::UpToDate {
            version: installed.to_string(),
            binary_path: paths.effective_binary(),
        });
    }

    let verified = client
        .download_verified_archive(&release, &update_cfg.download_mirrors)
        .await?;

    // Move `verified` and extract/verify inside `spawn_blocking` so cancelling this future
    // mid-extraction or mid-check still drops `TempFileGuard` cleanly on thread completion
    // and never leaks `<binary>.next` or the temporary archive.
    let staging_path = paths.staging_path()?;
    let config_check_owned = config_check_path.map(Path::to_path_buf);
    let (guard, config_fingerprint) = tokio::task::spawn_blocking(move || {
        let (_bytes, guard) = extract_sing_box_binary_guarded(
            verified.path(),
            &staging_path,
            MAX_EXTRACTED_BINARY_BYTES,
        )?;
        drop(verified);
        verify_staged_binary(&staging_path, config_check_owned.as_deref())?;
        let fingerprint = config_check_owned
            .as_deref()
            .and_then(read_config_fingerprint);
        Ok::<_, CantoError>((guard, fingerprint))
    })
    .await
    .map_err(|e| CantoError::Process(format!("staging task panicked: {e}")))??;

    let staged = StagedSingBox {
        guard,
        release,
        previous_version,
        config_fingerprint,
    };
    Ok(StageOutcome::Staged(Box::new(staged)))
}

fn probe_current_for_idempotency(paths: &SingBoxBinaryPaths) -> Option<BinaryProbe> {
    if paths.is_explicit() || paths.managed_path().is_file() {
        probe_optional_binary(paths.managed_path())
    } else {
        probe_binary_version(paths.configured()).ok()
    }
}

pub fn probe_version_label(probe: &BinaryProbe) -> String {
    probe
        .parsed_version
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| probe.first_line.clone())
}

/// Validates a staged binary via `<staging> version` and optional `<staging> check -c <config>`.
pub fn verify_staged_binary(
    binary: &Path,
    config_check_path: Option<&Path>,
) -> Result<BinaryProbe> {
    let probe = probe_binary_version(binary).map_err(|e| {
        CantoError::Config(format!(
            "staged sing-box binary '{}' failed version check: {e}",
            binary.display()
        ))
    })?;

    if let Some(cfg_path) = config_check_path
        && cfg_path.is_file()
    {
        run_sing_box_check(binary, cfg_path)?;
    }

    Ok(probe)
}

pub fn run_sing_box_check(binary: &Path, config_path: &Path) -> Result<()> {
    SingBoxValidator::new(binary.to_path_buf()).validate_config(config_path)
}

pub struct StandbyInstallRequest<'a> {
    pub paths: &'a SingBoxBinaryPaths,
    pub update_cfg: &'a SingBoxUpdateSettings,
    pub work_dir: &'a Path,
    pub config_path: &'a Path,
    pub version_override: Option<&'a str>,
    pub force: bool,
    pub client: &'a GitHubReleaseClient,
}

/// Downloads, SHA256-verifies, validates (`<staging> version` plus `<staging> check` only
/// when `config_path` exists), and atomically installs a managed **sing-box binary** while
/// the gateway is in standby (`Uninitialized`, `Stopped`, or `Error`) with no running child.
pub async fn install_standby(req: StandbyInstallRequest<'_>) -> Result<SingBoxInstallOutcome> {
    install_with_operation(
        req.paths,
        req.update_cfg,
        req.work_dir,
        Some(req.config_path),
        req.version_override,
        req.force,
        false,
        "install",
        req.client,
    )
    .await
}

/// Offline download, verify, and atomic install (caller must verify no live `canto.sock`).
#[allow(clippy::too_many_arguments)]
pub async fn install_offline(
    paths: &SingBoxBinaryPaths,
    update_cfg: &SingBoxUpdateSettings,
    work_dir: &Path,
    config_path: &Path,
    version_override: Option<&str>,
    force: bool,
    skip_config_check: bool,
    client: &GitHubReleaseClient,
) -> Result<SingBoxInstallOutcome> {
    install_with_operation(
        paths,
        update_cfg,
        work_dir,
        Some(config_path),
        version_override,
        force,
        skip_config_check,
        "install",
        client,
    )
    .await
}

/// Optional startup bootstrap: downloads only when `[singbox.update].auto_download = true`
/// AND the effective sing-box binary is missing. Never silently upgrades an existing binary.
pub async fn bootstrap_if_missing(
    paths: &SingBoxBinaryPaths,
    update_cfg: &SingBoxUpdateSettings,
    work_dir: &Path,
    client: &GitHubReleaseClient,
) -> Result<Option<SingBoxInstallOutcome>> {
    if !update_cfg.auto_download {
        return Ok(None);
    }
    match probe_binary_version(&paths.effective_binary()) {
        Ok(_) => return Ok(None),
        Err(CantoError::SingBoxNotFound(_)) => {}
        Err(other) => return Err(other),
    }
    info!(
        "sing-box binary missing; auto_download=true, bootstrapping '{}' (version spec '{}')",
        paths.managed_path().display(),
        update_cfg.version
    );
    let outcome = install_with_operation(
        paths,
        update_cfg,
        work_dir,
        None,
        None,
        false,
        true,
        "bootstrap",
        client,
    )
    .await?;
    Ok(Some(outcome))
}

#[allow(clippy::too_many_arguments)]
async fn install_with_operation(
    paths: &SingBoxBinaryPaths,
    update_cfg: &SingBoxUpdateSettings,
    work_dir: &Path,
    config_path: Option<&Path>,
    version_override: Option<&str>,
    force: bool,
    skip_config_check: bool,
    operation: &str,
    client: &GitHubReleaseClient,
) -> Result<SingBoxInstallOutcome> {
    let config_check_path = config_path.filter(|p| !skip_config_check && p.is_file());

    let staged = match stage_release_binary(
        paths,
        update_cfg,
        version_override,
        force,
        config_check_path,
        client,
    )
    .await?
    {
        StageOutcome::UpToDate {
            version,
            binary_path,
        } => {
            return Ok(SingBoxInstallOutcome {
                up_to_date: true,
                binary_path,
                previous_version: Some(version.clone()),
                current_version: version,
                asset_target: String::new(),
                backup_path: None,
            });
        }
        StageOutcome::Staged(s) => *s,
    };

    commit_offline_staged(paths, work_dir, update_cfg.keep_backup, operation, staged)
}

fn commit_offline_staged(
    paths: &SingBoxBinaryPaths,
    work_dir: &Path,
    keep_backup: bool,
    operation: &str,
    mut staged: StagedSingBox,
) -> Result<SingBoxInstallOutcome> {
    let managed = paths.managed_path();
    if let Some(parent) = managed.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let meta_path = sing_box_meta_path(work_dir);
    let prev_meta = read_sing_box_meta(&meta_path);
    let backup_path = paths.backup_path()?;
    let mut saved_backup_path = None;
    let mut backup_version = None;
    let mut backup_sha256 = None;
    let mut backup_asset_target = None;
    if keep_backup && managed.is_file() {
        backup_version = staged.previous_version.clone();
        backup_sha256 = prev_meta.as_ref().and_then(|m| m.sha256.clone());
        backup_asset_target = prev_meta.as_ref().map(|m| m.asset_target.clone());
        fs::rename(managed, &backup_path)?;
        saved_backup_path = Some(backup_path.clone());
    }

    if let Err(err) = fs::rename(staged.staging_path(), managed) {
        if saved_backup_path.is_some()
            && let Err(restore_err) = fs::rename(&backup_path, managed)
        {
            warn!(
                "Failed to restore previous binary from '{}' after install error: {restore_err}",
                backup_path.display()
            );
        }
        return Err(err.into());
    }
    staged.disarm();

    if !keep_backup
        && backup_path.exists()
        && let Err(e) = fs::remove_file(&backup_path)
    {
        warn!(
            "Failed to remove stale backup '{}': {e}",
            backup_path.display()
        );
    }

    let version_str = staged.release.version.to_string();
    let meta = SingBoxMeta {
        binary_path: managed.display().to_string(),
        version: version_str.clone(),
        asset_target: staged.release.target.clone(),
        sha256: Some(staged.release.sha256.clone()),
        installed_at: now_rfc3339(),
        last_operation: operation.to_string(),
        backup_version,
        backup_sha256,
        backup_asset_target,
    };
    if let Err(e) = write_sing_box_meta(&meta_path, &meta) {
        warn!("Failed to persist sing-box.meta.json: {e}");
    }

    Ok(SingBoxInstallOutcome {
        up_to_date: false,
        binary_path: managed.to_path_buf(),
        previous_version: staged.previous_version,
        current_version: version_str,
        asset_target: staged.release.target,
        backup_path: saved_backup_path,
    })
}

/// Rolls back the managed binary directly on disk from `<binary>.prev` while the gateway is stopped.
/// Atomically replaces the active binary with `<binary>.prev`, removing the backup so subsequent
/// rollbacks cannot loop back to the broken version.
pub fn rollback_offline(
    paths: &SingBoxBinaryPaths,
    work_dir: &Path,
    config_path: &Path,
) -> Result<SingBoxRollbackOutcome> {
    let backup_path = paths.backup_path()?;
    if !backup_path.is_file() {
        return Err(CantoError::NotFound(format!(
            "no sing-box backup found at '{}'",
            backup_path.display()
        )));
    }

    let managed = paths.managed_path();
    let previous_version = probe_optional_binary(managed).map(|p| probe_version_label(&p));
    let config_check = config_path.is_file().then_some(config_path);
    let restored_probe = verify_staged_binary(&backup_path, config_check)?;
    let restored_version = probe_version_label(&restored_probe);

    if let Some(parent) = managed.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::rename(&backup_path, managed)?;

    let prev_meta = read_sing_box_meta(&sing_box_meta_path(work_dir));
    let meta = SingBoxMeta {
        binary_path: managed.display().to_string(),
        version: restored_version.clone(),
        asset_target: prev_meta
            .as_ref()
            .and_then(|m| m.backup_asset_target.clone())
            .or_else(|| prev_meta.as_ref().map(|m| m.asset_target.clone()))
            .unwrap_or_else(|| "unknown".to_string()),
        sha256: prev_meta.as_ref().and_then(|m| m.backup_sha256.clone()),
        installed_at: now_rfc3339(),
        last_operation: "rollback".to_string(),
        backup_version: None,
        backup_sha256: None,
        backup_asset_target: None,
    };
    if let Err(e) = write_sing_box_meta(&sing_box_meta_path(work_dir), &meta) {
        warn!("Failed to persist sing-box.meta.json after rollback: {e}");
    }

    Ok(SingBoxRollbackOutcome {
        binary_path: managed.to_path_buf(),
        previous_version,
        restored_version,
    })
}
