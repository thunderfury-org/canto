use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tokio::process::Child;
use tokio::select;
use tracing::{error, info, warn};

use crate::control::{
    CommittedMetaInput, GatewayControlHandle, PendingSingBoxSwitch, SingBoxInflightGuard,
    SingBoxOperation, SingBoxOutcomeUpdate, SingBoxUpdateResponse, SingBoxUpdateStatus,
    build_committed_meta,
};
use crate::error::{CantoError, Result};
use crate::singbox::{
    SingBoxBinaryPaths, StagedSingBox, probe_optional_binary, probe_version_label,
    read_config_fingerprint, read_sing_box_meta, run_sing_box_check, sing_box_meta_path,
    verify_staged_binary, write_sing_box_meta,
};

/// Serialized binary switch plan executed inside the supervisor loop after Phase 1 completes
/// (or directly for an online rollback request).
pub struct BinarySwitchPlan {
    pub kind: BinarySwitchKind,
    pub binary_paths: SingBoxBinaryPaths,
    pub work_dir: PathBuf,
    pub config_path: PathBuf,
    pub keep_backup: bool,
    pub control_handle: GatewayControlHandle,
    pub guard: SingBoxInflightGuard,
}

pub enum BinarySwitchKind {
    Update { staged: Box<StagedSingBox> },
    Rollback,
}

impl BinarySwitchPlan {
    pub fn for_update(
        switch: PendingSingBoxSwitch,
        binary_paths: SingBoxBinaryPaths,
        work_dir: PathBuf,
        config_path: PathBuf,
        keep_backup: bool,
        control_handle: GatewayControlHandle,
    ) -> Self {
        Self {
            kind: BinarySwitchKind::Update {
                staged: Box::new(switch.staged),
            },
            binary_paths,
            work_dir,
            config_path,
            keep_backup,
            control_handle,
            guard: switch.guard,
        }
    }

    pub fn for_rollback(
        guard: SingBoxInflightGuard,
        binary_paths: SingBoxBinaryPaths,
        work_dir: PathBuf,
        config_path: PathBuf,
        keep_backup: bool,
        control_handle: GatewayControlHandle,
    ) -> Self {
        Self {
            kind: BinarySwitchKind::Rollback,
            binary_paths,
            work_dir,
            config_path,
            keep_backup,
            control_handle,
            guard,
        }
    }
}

pub(crate) enum SwitchOutcome {
    /// New (or restored last-good) child process is alive and supervised.
    Continue(Child),
    /// Shutdown signal arrived during the health window; supervisor should exit cleanly.
    Shutdown,
}

enum SwapRecord {
    Update {
        had_existing_managed: bool,
        previous_version: Option<String>,
        target_version: String,
        asset_target: String,
        sha256: String,
        backup_path: PathBuf,
        rollback_old_path: PathBuf,
        managed_path: PathBuf,
    },
    Rollback {
        previous_version: Option<String>,
        restored_version: String,
        backup_path: PathBuf,
        rollback_old_path: PathBuf,
        managed_path: PathBuf,
    },
}

impl SwapRecord {
    fn operation(&self) -> SingBoxOperation {
        match self {
            Self::Update { .. } => SingBoxOperation::Update,
            Self::Rollback { .. } => SingBoxOperation::Rollback,
        }
    }

    fn previous_version(&self) -> Option<&str> {
        match self {
            Self::Update {
                previous_version, ..
            }
            | Self::Rollback {
                previous_version, ..
            } => previous_version.as_deref(),
        }
    }

    fn target_version(&self) -> &str {
        match self {
            Self::Update { target_version, .. } => target_version,
            Self::Rollback {
                restored_version, ..
            } => restored_version,
        }
    }

    fn revert_on_disk(&self) -> Result<()> {
        match self {
            Self::Update {
                had_existing_managed,
                rollback_old_path,
                managed_path,
                ..
            } => {
                if *had_existing_managed {
                    fs::rename(rollback_old_path, managed_path)?;
                } else {
                    let _ = fs::remove_file(managed_path);
                }
                Ok(())
            }
            Self::Rollback {
                backup_path,
                rollback_old_path,
                managed_path,
                ..
            } => {
                if managed_path.is_file() {
                    fs::rename(managed_path, backup_path)?;
                }
                if rollback_old_path.is_file() {
                    fs::rename(rollback_old_path, managed_path)?;
                }
                Ok(())
            }
        }
    }
}

enum HealthResult {
    Healthy,
    ExitedEarly(String),
    Shutdown,
}

/// Executes Phase 2 swap, restart (without tearing down nftables), health window observation,
/// automatic rollback to `<binary>.prev`, metadata persistence, and status snapshot updates.
pub(crate) async fn execute_binary_switch<S, T, C>(
    plan: BinarySwitchPlan,
    mut current_child: Child,
    health_window: Duration,
    #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
    mut spawn_child: S,
    mut terminate_child: T,
    mut on_child_started: C,
) -> Result<SwitchOutcome>
where
    S: AsyncFnMut() -> Result<Child>,
    T: AsyncFnMut(&mut Child),
    C: FnMut(Option<u32>),
{
    let BinarySwitchPlan {
        kind,
        binary_paths,
        work_dir,
        config_path,
        keep_backup,
        control_handle,
        guard,
    } = plan;

    let managed_path = binary_paths.managed_path().to_path_buf();
    let backup_path = match binary_paths.backup_path() {
        Ok(p) => p,
        Err(e) => {
            complete_failed_no_restart(
                &control_handle,
                &binary_paths,
                match &kind {
                    BinarySwitchKind::Update { .. } => SingBoxOperation::Update,
                    BinarySwitchKind::Rollback => SingBoxOperation::Rollback,
                },
                None,
                e.to_string(),
                guard,
            );
            return Ok(SwitchOutcome::Continue(current_child));
        }
    };

    let rollback_old_path = match binary_paths.rollback_old_path() {
        Ok(p) => p,
        Err(e) => {
            complete_failed_no_restart(
                &control_handle,
                &binary_paths,
                match &kind {
                    BinarySwitchKind::Update { .. } => SingBoxOperation::Update,
                    BinarySwitchKind::Rollback => SingBoxOperation::Rollback,
                },
                None,
                e.to_string(),
                guard,
            );
            return Ok(SwitchOutcome::Continue(current_child));
        }
    };

    // Pre-stop validation: keep the live sing-box untouched if checks fail before swap.
    let prepared = match kind {
        BinarySwitchKind::Update { mut staged } => {
            if config_path.is_file() {
                let current_fp = read_config_fingerprint(&config_path);
                if current_fp != staged.config_fingerprint {
                    info!("Runtime config changed during staging; re-running `<staging> check`");
                    if let Err(err) = run_sing_box_check(staged.staging_path(), &config_path) {
                        complete_failed_no_restart(
                            &control_handle,
                            &binary_paths,
                            SingBoxOperation::Update,
                            Some(staged.release.version.to_string()),
                            err.to_string(),
                            guard,
                        );
                        return Ok(SwitchOutcome::Continue(current_child));
                    }
                }
            }
            if let Some(parent) = managed_path.parent()
                && !parent.as_os_str().is_empty()
                && let Err(e) = fs::create_dir_all(parent)
            {
                complete_failed_no_restart(
                    &control_handle,
                    &binary_paths,
                    SingBoxOperation::Update,
                    Some(staged.release.version.to_string()),
                    format!("failed to create directory '{}': {e}", parent.display()),
                    guard,
                );
                return Ok(SwitchOutcome::Continue(current_child));
            }
            let target_version = staged.release.version.to_string();
            let asset_target = staged.release.target.clone();
            let sha256 = staged.release.sha256.clone();
            let previous_version = staged.previous_version.clone();
            let had_existing_managed = managed_path.is_file();

            // Stop existing sing-box without touching nftables before swapping the executable.
            info!(
                "Switching sing-box binary ({} -> {target_version}); stopping current process",
                previous_version.as_deref().unwrap_or("unknown")
            );
            terminate_child(&mut current_child).await;
            on_child_started(None);

            // Stage the current binary into `<binary>.rollback-old` so an existing `<binary>.prev`
            // is never clobbered if the new binary fails to start or crashes during the health window.
            if had_existing_managed && let Err(e) = fs::rename(&managed_path, &rollback_old_path) {
                return recover_after_swap_io_error(
                    e,
                    "failed to move current sing-box binary aside before swap",
                    &binary_paths,
                    &control_handle,
                    SingBoxOperation::Update,
                    previous_version,
                    Some(target_version),
                    guard,
                    spawn_child,
                    on_child_started,
                )
                .await;
            }
            if let Err(e) = fs::rename(staged.staging_path(), &managed_path) {
                if had_existing_managed
                    && let Err(re) = fs::rename(&rollback_old_path, &managed_path)
                {
                    warn!("Failed to restore previous binary after rename failure: {re}");
                }
                return recover_after_swap_io_error(
                    e,
                    "failed to install staged sing-box binary",
                    &binary_paths,
                    &control_handle,
                    SingBoxOperation::Update,
                    previous_version,
                    Some(target_version),
                    guard,
                    spawn_child,
                    on_child_started,
                )
                .await;
            }
            staged.disarm();

            SwapRecord::Update {
                had_existing_managed,
                previous_version,
                target_version,
                asset_target,
                sha256,
                backup_path,
                rollback_old_path,
                managed_path,
            }
        }
        BinarySwitchKind::Rollback => {
            if !backup_path.is_file() {
                complete_failed_no_restart(
                    &control_handle,
                    &binary_paths,
                    SingBoxOperation::Rollback,
                    None,
                    format!("no sing-box backup found at '{}'", backup_path.display()),
                    guard,
                );
                return Ok(SwitchOutcome::Continue(current_child));
            }
            let cfg_check = config_path.is_file().then_some(config_path.as_path());
            let backup_probe = match verify_staged_binary(&backup_path, cfg_check) {
                Ok(probe) => probe,
                Err(e) => {
                    complete_failed_no_restart(
                        &control_handle,
                        &binary_paths,
                        SingBoxOperation::Rollback,
                        None,
                        e.to_string(),
                        guard,
                    );
                    return Ok(SwitchOutcome::Continue(current_child));
                }
            };
            let previous_version =
                probe_optional_binary(&managed_path).map(|p| probe_version_label(&p));
            let restored_version = probe_version_label(&backup_probe);

            info!(
                "Rolling back sing-box binary ({} -> {restored_version}); stopping current process",
                previous_version.as_deref().unwrap_or("unknown")
            );
            terminate_child(&mut current_child).await;
            on_child_started(None);

            if managed_path.is_file()
                && let Err(e) = fs::rename(&managed_path, &rollback_old_path)
            {
                return recover_after_swap_io_error(
                    e,
                    "failed to move current sing-box binary aside during rollback",
                    &binary_paths,
                    &control_handle,
                    SingBoxOperation::Rollback,
                    previous_version,
                    Some(restored_version),
                    guard,
                    spawn_child,
                    on_child_started,
                )
                .await;
            }
            if let Err(e) = fs::rename(&backup_path, &managed_path) {
                if rollback_old_path.is_file()
                    && let Err(re) = fs::rename(&rollback_old_path, &managed_path)
                {
                    warn!("Failed to restore current binary after rollback rename error: {re}");
                }
                return recover_after_swap_io_error(
                    e,
                    "failed to move backup sing-box binary into place",
                    &binary_paths,
                    &control_handle,
                    SingBoxOperation::Rollback,
                    previous_version,
                    Some(restored_version),
                    guard,
                    spawn_child,
                    on_child_started,
                )
                .await;
            }

            SwapRecord::Rollback {
                previous_version,
                restored_version,
                backup_path,
                rollback_old_path,
                managed_path,
            }
        }
    };

    let mut new_child = match spawn_child().await {
        Ok(child) => child,
        Err(err) => {
            return rollback_and_restore(
                prepared,
                format!("failed to start new sing-box binary: {err}"),
                &binary_paths,
                &control_handle,
                guard,
                spawn_child,
                on_child_started,
            )
            .await;
        }
    };
    let new_pid = new_child.id();
    on_child_started(new_pid);

    info!(
        "Observing sing-box binary {} (pid={new_pid:?}) for {}s health window",
        prepared.target_version(),
        health_window.as_secs()
    );
    #[cfg(unix)]
    let health = observe_health_window(&mut new_child, health_window, sigterm).await;
    #[cfg(not(unix))]
    let health = observe_health_window(&mut new_child, health_window).await;

    match health {
        HealthResult::Shutdown => {
            info!(
                "Shutdown signal received during sing-box health window; terminating child and reverting unverified swap"
            );
            terminate_child(&mut new_child).await;
            on_child_started(None);
            if let Err(e) = prepared.revert_on_disk() {
                warn!("Failed to revert unverified binary during shutdown: {e}");
            }
            drop(guard);
            Ok(SwitchOutcome::Shutdown)
        }
        HealthResult::ExitedEarly(reason) => {
            on_child_started(None);
            rollback_and_restore(
                prepared,
                reason,
                &binary_paths,
                &control_handle,
                guard,
                spawn_child,
                on_child_started,
            )
            .await
        }
        HealthResult::Healthy => {
            finalize_healthy_switch(
                prepared,
                keep_backup,
                new_pid,
                &binary_paths,
                &work_dir,
                &control_handle,
                guard,
            );
            Ok(SwitchOutcome::Continue(new_child))
        }
    }
}

#[cfg(unix)]
async fn observe_health_window(
    child: &mut Child,
    health_window: Duration,
    sigterm: &mut tokio::signal::unix::Signal,
) -> HealthResult {
    select! {
        status = child.wait() => format_early_exit(status),
        _ = tokio::signal::ctrl_c() => HealthResult::Shutdown,
        _ = sigterm.recv() => HealthResult::Shutdown,
        _ = tokio::time::sleep(health_window) => HealthResult::Healthy,
    }
}

#[cfg(not(unix))]
async fn observe_health_window(child: &mut Child, health_window: Duration) -> HealthResult {
    select! {
        status = child.wait() => format_early_exit(status),
        _ = tokio::signal::ctrl_c() => HealthResult::Shutdown,
        _ = tokio::time::sleep(health_window) => HealthResult::Healthy,
    }
}

fn format_early_exit(status: std::io::Result<std::process::ExitStatus>) -> HealthResult {
    match status {
        Ok(exit) => HealthResult::ExitedEarly(format!(
            "new sing-box binary exited during health window with status {exit}"
        )),
        Err(err) => HealthResult::ExitedEarly(format!(
            "error waiting on new sing-box binary during health window: {err}"
        )),
    }
}

fn finalize_healthy_switch(
    record: SwapRecord,
    keep_backup: bool,
    new_pid: Option<u32>,
    binary_paths: &SingBoxBinaryPaths,
    work_dir: &std::path::Path,
    control_handle: &GatewayControlHandle,
    guard: SingBoxInflightGuard,
) {
    match record {
        SwapRecord::Update {
            had_existing_managed,
            previous_version,
            target_version,
            asset_target,
            sha256,
            backup_path,
            rollback_old_path,
            managed_path,
        } => {
            let meta_path = sing_box_meta_path(work_dir);
            let prev_meta = read_sing_box_meta(&meta_path);
            let (has_backup, backup_version, backup_sha256, backup_asset_target) =
                if keep_backup && had_existing_managed {
                    let b_sha = prev_meta.as_ref().and_then(|m| m.sha256.clone());
                    let b_target = prev_meta.as_ref().map(|m| m.asset_target.clone());
                    if let Err(e) = fs::rename(&rollback_old_path, &backup_path) {
                        warn!(
                            "Failed to promote '{}' to backup '{}': {e}",
                            rollback_old_path.display(),
                            backup_path.display()
                        );
                        (false, None, None, None)
                    } else {
                        (true, previous_version.clone(), b_sha, b_target)
                    }
                } else {
                    if rollback_old_path.exists()
                        && let Err(e) = fs::remove_file(&rollback_old_path)
                    {
                        warn!(
                            "Failed to remove temporary rollback binary '{}': {e}",
                            rollback_old_path.display()
                        );
                    }
                    if backup_path.exists()
                        && let Err(e) = fs::remove_file(&backup_path)
                    {
                        warn!(
                            "Failed to remove temporary backup '{}': {e}",
                            backup_path.display()
                        );
                    }
                    (false, None, None, None)
                };
            let meta = build_committed_meta(CommittedMetaInput {
                binary_path: &managed_path,
                version: &target_version,
                asset_target: &asset_target,
                sha256: Some(sha256),
                operation: SingBoxOperation::Update,
                backup_version: backup_version.clone(),
                backup_sha256,
                backup_asset_target,
            });
            if let Err(e) = write_sing_box_meta(&meta_path, &meta) {
                warn!("Failed to persist sing-box.meta.json after update: {e}");
            }
            let msg =
                format!("sing-box binary updated to {target_version} and passed health window");
            control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
                binary_path: binary_paths.display_effective_binary(),
                managed: binary_paths.is_using_managed(),
                installed_version: Some(target_version.clone()),
                has_backup,
                backup_version,
                operation: SingBoxOperation::Update,
                target_version: Some(target_version.clone()),
                outcome: SingBoxUpdateStatus::Applied,
                reason: msg.clone(),
            });
            guard.complete(Ok(SingBoxUpdateResponse {
                status: SingBoxUpdateStatus::Applied,
                message: msg,
                previous_version,
                current_version: Some(target_version.clone()),
                target_version: Some(target_version),
                restarted_sing_box: true,
                sing_box_pid: new_pid,
            }));
        }
        SwapRecord::Rollback {
            previous_version,
            restored_version,
            backup_path: _,
            rollback_old_path,
            managed_path,
        } => {
            if rollback_old_path.exists()
                && let Err(e) = fs::remove_file(&rollback_old_path)
            {
                warn!(
                    "Failed to remove rolled-back binary '{}': {e}",
                    rollback_old_path.display()
                );
            }
            let prev_meta = read_sing_box_meta(&sing_box_meta_path(work_dir));
            let asset_target = prev_meta
                .as_ref()
                .and_then(|m| m.backup_asset_target.clone())
                .or_else(|| prev_meta.as_ref().map(|m| m.asset_target.clone()))
                .unwrap_or_else(|| "unknown".to_string());
            let restored_sha256 = prev_meta.as_ref().and_then(|m| m.backup_sha256.clone());
            let meta = build_committed_meta(CommittedMetaInput {
                binary_path: &managed_path,
                version: &restored_version,
                asset_target: &asset_target,
                sha256: restored_sha256,
                operation: SingBoxOperation::Rollback,
                backup_version: None,
                backup_sha256: None,
                backup_asset_target: None,
            });
            if let Err(e) = write_sing_box_meta(&sing_box_meta_path(work_dir), &meta) {
                warn!("Failed to persist sing-box.meta.json after rollback: {e}");
            }
            let msg = format!(
                "sing-box binary rolled back to {restored_version} and passed health window"
            );
            control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
                binary_path: binary_paths.display_effective_binary(),
                managed: binary_paths.is_using_managed(),
                installed_version: Some(restored_version.clone()),
                has_backup: false,
                backup_version: None,
                operation: SingBoxOperation::Rollback,
                target_version: Some(restored_version.clone()),
                outcome: SingBoxUpdateStatus::Applied,
                reason: msg.clone(),
            });
            guard.complete(Ok(SingBoxUpdateResponse {
                status: SingBoxUpdateStatus::Applied,
                message: msg,
                previous_version,
                current_version: Some(restored_version.clone()),
                target_version: Some(restored_version),
                restarted_sing_box: true,
                sing_box_pid: new_pid,
            }));
        }
    }
}

async fn rollback_and_restore<S, C>(
    record: SwapRecord,
    failure_reason: String,
    binary_paths: &SingBoxBinaryPaths,
    control_handle: &GatewayControlHandle,
    guard: SingBoxInflightGuard,
    mut spawn_child: S,
    mut on_child_started: C,
) -> Result<SwitchOutcome>
where
    S: AsyncFnMut() -> Result<Child>,
    C: FnMut(Option<u32>),
{
    error!("{failure_reason}; rolling back sing-box binary without tearing down nftables");
    let op = record.operation();
    let target_ver = record.target_version().to_string();
    let prev_ver = record.previous_version().map(ToString::to_string);

    if let Err(revert_err) = record.revert_on_disk() {
        let msg = format!("{failure_reason}; failed to restore backup binary: {revert_err}");
        let snap = control_handle.snapshot();
        control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
            binary_path: binary_paths.display_effective_binary(),
            managed: binary_paths.is_using_managed(),
            installed_version: snap.sing_box.installed_version,
            has_backup: binary_paths.backup_path().is_ok_and(|p| p.is_file()),
            backup_version: snap.sing_box.backup_version,
            operation: op,
            target_version: Some(target_ver),
            outcome: SingBoxUpdateStatus::Failed,
            reason: msg.clone(),
        });
        guard.complete(Err(CantoError::Process(msg.clone())));
        return Err(CantoError::Process(msg));
    }

    match spawn_child().await {
        Ok(restored_child) => {
            let restored_pid = restored_child.id();
            on_child_started(restored_pid);
            let msg = format!(
                "{failure_reason}; automatically rolled back to last-good sing-box binary ({})",
                prev_ver.as_deref().unwrap_or("unknown")
            );
            let has_backup = binary_paths.backup_path().is_ok_and(|p| p.is_file());
            let backup_version = if has_backup {
                binary_paths
                    .backup_path()
                    .ok()
                    .as_deref()
                    .and_then(probe_optional_binary)
                    .map(|p| probe_version_label(&p))
            } else {
                None
            };
            control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
                binary_path: binary_paths.display_effective_binary(),
                managed: binary_paths.is_using_managed(),
                installed_version: prev_ver.clone(),
                has_backup,
                backup_version,
                operation: op,
                target_version: Some(target_ver.clone()),
                outcome: SingBoxUpdateStatus::RolledBack,
                reason: msg.clone(),
            });
            guard.complete(Ok(SingBoxUpdateResponse {
                status: SingBoxUpdateStatus::RolledBack,
                message: msg,
                previous_version: prev_ver.clone(),
                current_version: prev_ver,
                target_version: Some(target_ver),
                restarted_sing_box: true,
                sing_box_pid: restored_pid,
            }));
            Ok(SwitchOutcome::Continue(restored_child))
        }
        Err(restart_err) => {
            let msg = format!(
                "{failure_reason}; restored last-good binary but restart failed: {restart_err}"
            );
            let snap = control_handle.snapshot();
            control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
                binary_path: binary_paths.display_effective_binary(),
                managed: binary_paths.is_using_managed(),
                installed_version: prev_ver,
                has_backup: binary_paths.backup_path().is_ok_and(|p| p.is_file()),
                backup_version: snap.sing_box.backup_version,
                operation: op,
                target_version: Some(target_ver),
                outcome: SingBoxUpdateStatus::Failed,
                reason: msg.clone(),
            });
            guard.complete(Err(CantoError::Process(msg.clone())));
            Err(CantoError::Process(msg))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn recover_after_swap_io_error<S, C>(
    io_err: std::io::Error,
    context: &str,
    binary_paths: &SingBoxBinaryPaths,
    control_handle: &GatewayControlHandle,
    operation: SingBoxOperation,
    previous_version: Option<String>,
    target_version: Option<String>,
    guard: SingBoxInflightGuard,
    mut spawn_child: S,
    mut on_child_started: C,
) -> Result<SwitchOutcome>
where
    S: AsyncFnMut() -> Result<Child>,
    C: FnMut(Option<u32>),
{
    let reason = format!("{context}: {io_err}");
    match spawn_child().await {
        Ok(child) => {
            let pid = child.id();
            on_child_started(pid);
            let snap = control_handle.snapshot();
            control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
                binary_path: binary_paths.display_effective_binary(),
                managed: binary_paths.is_using_managed(),
                installed_version: previous_version.clone(),
                has_backup: binary_paths.backup_path().is_ok_and(|p| p.is_file()),
                backup_version: snap.sing_box.backup_version,
                operation,
                target_version: target_version.clone(),
                outcome: SingBoxUpdateStatus::Failed,
                reason: reason.clone(),
            });
            guard.complete(Ok(SingBoxUpdateResponse {
                status: SingBoxUpdateStatus::Failed,
                message: reason,
                previous_version: previous_version.clone(),
                current_version: previous_version,
                target_version,
                restarted_sing_box: true,
                sing_box_pid: pid,
            }));
            Ok(SwitchOutcome::Continue(child))
        }
        Err(restart_err) => {
            let msg = format!("{reason}; restart of previous sing-box also failed: {restart_err}");
            guard.complete(Err(CantoError::Process(msg.clone())));
            Err(CantoError::Process(msg))
        }
    }
}

fn complete_failed_no_restart(
    control_handle: &GatewayControlHandle,
    binary_paths: &SingBoxBinaryPaths,
    operation: SingBoxOperation,
    target_version: Option<String>,
    reason: String,
    guard: SingBoxInflightGuard,
) {
    let snap = control_handle.snapshot();
    control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
        binary_path: binary_paths.display_effective_binary(),
        managed: binary_paths.is_using_managed(),
        installed_version: snap.sing_box.installed_version.clone(),
        has_backup: binary_paths.backup_path().is_ok_and(|p| p.is_file()),
        backup_version: snap.sing_box.backup_version,
        operation,
        target_version: target_version.clone(),
        outcome: SingBoxUpdateStatus::Failed,
        reason: reason.clone(),
    });
    guard.complete(Ok(SingBoxUpdateResponse {
        status: SingBoxUpdateStatus::Failed,
        message: reason,
        previous_version: snap.sing_box.installed_version.clone(),
        current_version: snap.sing_box.installed_version,
        target_version,
        restarted_sing_box: false,
        sing_box_pid: snap.sing_box_pid,
    }));
}
