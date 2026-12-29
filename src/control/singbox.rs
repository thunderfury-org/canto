use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use tokio::sync::{oneshot, watch};
use tracing::{info, warn};

use crate::config::SingBoxUpdateSettings;
use crate::control::protocol::{
    SingBoxObservabilitySnapshot, SingBoxOperation, SingBoxUpdateResponse, SingBoxUpdateStatus,
};
use crate::control::state::{ControlInner, GatewayCommand, GatewayControlHandle, lock_unpoisoned};
use crate::error::{CantoError, Result};
use crate::singbox::{
    GitHubReleaseClient, SingBoxBinaryPaths, SingBoxMeta, StageOutcome, StagedSingBox,
    probe_optional_binary, probe_version_label, read_sing_box_meta, resolve_display_target,
    sing_box_meta_path, stage_release_binary,
};
use crate::time::now_rfc3339;

/// Initial observability state for the gateway **sing-box binary**, assembled purely
/// from local disk metadata and probing without making any GitHub API requests.
#[derive(Debug, Clone)]
pub struct InitialSingBoxStatusConfig {
    pub binary_path: String,
    pub managed: bool,
    pub installed_version: Option<String>,
    pub version_spec: String,
    pub asset_target: String,
    pub keep_backup: bool,
    pub has_backup: bool,
    pub backup_version: Option<String>,
    pub last_operation_at: Option<String>,
    pub last_operation: Option<SingBoxOperation>,
    pub last_target_version: Option<String>,
    pub last_outcome: Option<SingBoxUpdateStatus>,
    pub last_reason: Option<String>,
}

impl Default for InitialSingBoxStatusConfig {
    fn default() -> Self {
        Self {
            binary_path: "sing-box".to_string(),
            managed: false,
            installed_version: None,
            version_spec: "1.14".to_string(),
            asset_target: "unknown".to_string(),
            keep_backup: false,
            has_backup: false,
            backup_version: None,
            last_operation_at: None,
            last_operation: None,
            last_target_version: None,
            last_outcome: None,
            last_reason: None,
        }
    }
}

impl InitialSingBoxStatusConfig {
    /// Builds initial observability purely from local binary probe, backup presence,
    /// and optional `work_dir/sing-box.meta.json` (never queries GitHub).
    pub fn from_local(
        paths: &SingBoxBinaryPaths,
        update_cfg: &SingBoxUpdateSettings,
        work_dir: &std::path::Path,
        installed_version: Option<String>,
    ) -> Self {
        let meta = read_sing_box_meta(&sing_box_meta_path(work_dir));
        let backup_path = paths.backup_path().ok();
        let has_backup = backup_path.as_ref().is_some_and(|p| p.is_file());
        let backup_version = if has_backup {
            backup_path
                .as_deref()
                .and_then(probe_optional_binary)
                .map(|p| probe_version_label(&p))
                .or_else(|| meta.as_ref().and_then(|m| m.backup_version.clone()))
        } else {
            None
        };
        let last_operation = meta
            .as_ref()
            .and_then(|m| parse_operation(&m.last_operation));
        Self {
            binary_path: paths.display_effective_binary(),
            managed: paths.is_using_managed(),
            installed_version,
            version_spec: update_cfg.version.clone(),
            asset_target: resolve_display_target(update_cfg.target.as_deref()),
            keep_backup: update_cfg.keep_backup,
            has_backup,
            backup_version,
            last_operation_at: meta.as_ref().map(|m| m.installed_at.clone()),
            last_operation,
            last_target_version: meta.as_ref().map(|m| m.version.clone()),
            last_outcome: last_operation.map(|_| SingBoxUpdateStatus::Applied),
            last_reason: None,
        }
    }

    pub fn into_snapshot(self) -> SingBoxObservabilitySnapshot {
        SingBoxObservabilitySnapshot {
            binary_path: self.binary_path,
            managed: self.managed,
            installed_version: self.installed_version,
            version_spec: self.version_spec,
            asset_target: self.asset_target,
            keep_backup: self.keep_backup,
            has_backup: self.has_backup,
            backup_version: self.backup_version,
            in_flight: false,
            last_operation_at: self.last_operation_at,
            last_operation: self.last_operation,
            last_target_version: self.last_target_version,
            last_outcome: self.last_outcome,
            last_reason: self.last_reason,
        }
    }
}

fn parse_operation(raw: &str) -> Option<SingBoxOperation> {
    match raw {
        "install" => Some(SingBoxOperation::Install),
        "bootstrap" => Some(SingBoxOperation::Bootstrap),
        "update" => Some(SingBoxOperation::Update),
        "rollback" => Some(SingBoxOperation::Rollback),
        _ => None,
    }
}

/// Completes or aborts a single in-flight **sing-box binary** operation (update or rollback),
/// guaranteeing the single-flight slot is cleared and waiting callers wake up on drop.
pub struct SingBoxInflightGuard {
    generation: u64,
    inner: Arc<Mutex<ControlInner>>,
    tx: Option<oneshot::Sender<Result<SingBoxUpdateResponse>>>,
    finished: bool,
}

impl SingBoxInflightGuard {
    pub(crate) fn new(
        generation: u64,
        inner: Arc<Mutex<ControlInner>>,
        tx: oneshot::Sender<Result<SingBoxUpdateResponse>>,
    ) -> Self {
        Self {
            generation,
            inner,
            tx: Some(tx),
            finished: false,
        }
    }

    pub fn complete(mut self, result: Result<SingBoxUpdateResponse>) {
        self.clear_inflight();
        self.finished = true;
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(result);
        }
    }

    fn clear_inflight(&self) {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.sing_box_inflight == Some(self.generation) {
            inner.sing_box_inflight = None;
            inner.snapshot.sing_box.in_flight = false;
            inner.lifecycle_free_notify.notify_waiters();
        }
    }
}

impl Drop for SingBoxInflightGuard {
    fn drop(&mut self) {
        self.clear_inflight();
        if !self.finished
            && let Some(tx) = self.tx.take()
        {
            let _ = tx.send(Err(CantoError::Process(
                "sing-box binary operation interrupted".to_string(),
            )));
        }
    }
}

/// Payload handed from Phase 1 (async download/verify/pre-check) to the supervisor loop
/// for serialized Phase 2 atomic swap and health-window supervision.
pub struct PendingSingBoxSwitch {
    pub staged: StagedSingBox,
    pub guard: SingBoxInflightGuard,
}

/// Updated fields applied to `GatewayStatusSnapshot.sing_box` after an operation settles.
#[derive(Debug, Clone)]
pub struct SingBoxOutcomeUpdate {
    pub binary_path: String,
    pub managed: bool,
    pub installed_version: Option<String>,
    pub has_backup: bool,
    pub backup_version: Option<String>,
    pub operation: SingBoxOperation,
    pub target_version: Option<String>,
    pub outcome: SingBoxUpdateStatus,
    pub reason: String,
}

impl GatewayControlHandle {
    /// Reserves the independent single-flight **sing-box binary** slot and dispatches an
    /// online update. Concurrent requests immediately return `CantoError::Conflict`.
    pub async fn update_sing_box(
        &self,
        version: Option<String>,
        force: bool,
    ) -> Result<SingBoxUpdateResponse> {
        let (guard, rx) = self.begin_sing_box_op("sing-box binary update")?;
        if self
            .cmd_tx
            .send(GatewayCommand::UpdateSingBox {
                version,
                force,
                guard,
            })
            .await
            .is_err()
        {
            return Err(CantoError::Process(
                "gateway supervisor is shutting down".to_string(),
            ));
        }
        await_sing_box_reply(rx).await
    }

    /// Reserves the independent single-flight **sing-box binary** slot and dispatches an
    /// online rollback to `<binary>.prev`. Concurrent requests return `CantoError::Conflict`.
    pub async fn rollback_sing_box(&self) -> Result<SingBoxUpdateResponse> {
        let (guard, rx) = self.begin_sing_box_op("sing-box binary rollback")?;
        if self
            .cmd_tx
            .send(GatewayCommand::RollbackSingBox { guard })
            .await
            .is_err()
        {
            return Err(CantoError::Process(
                "gateway supervisor is shutting down".to_string(),
            ));
        }
        await_sing_box_reply(rx).await
    }

    /// Delivers a Phase 1 staged binary to the supervisor loop for serialized swap.
    pub async fn dispatch_staged_sing_box_switch(
        &self,
        switch: PendingSingBoxSwitch,
    ) -> Result<()> {
        self.cmd_tx
            .send(GatewayCommand::ApplyStagedSingBox(Box::new(switch)))
            .await
            .map_err(|_| CantoError::Process("gateway supervisor is shutting down".to_string()))
    }

    pub fn record_sing_box_outcome(&self, update: SingBoxOutcomeUpdate) {
        let now = now_rfc3339();
        let outcome = update.outcome;
        let op = update.operation;
        let reason = update.reason.clone();
        let mut inner = lock_unpoisoned(&self.inner);
        let sb = &mut inner.snapshot.sing_box;
        sb.binary_path = update.binary_path;
        sb.managed = update.managed;
        sb.installed_version = update.installed_version;
        sb.has_backup = update.has_backup;
        sb.backup_version = update.backup_version;
        sb.last_operation_at = Some(now);
        sb.last_operation = Some(update.operation);
        sb.last_target_version = update.target_version;
        sb.last_outcome = Some(update.outcome);
        sb.last_reason = Some(update.reason);
        drop(inner);
        let level = match outcome {
            SingBoxUpdateStatus::Applied | SingBoxUpdateStatus::UpToDate => "info",
            SingBoxUpdateStatus::RolledBack | SingBoxUpdateStatus::Failed => "warn",
        };
        self.log_event(
            level,
            format!(
                "sing-box {} ({}): {}",
                op.as_str(),
                outcome.as_str(),
                reason
            ),
        );
    }

    fn begin_sing_box_op(
        &self,
        label: &str,
    ) -> Result<(
        SingBoxInflightGuard,
        oneshot::Receiver<Result<SingBoxUpdateResponse>>,
    )> {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.lifecycle_inflight.is_some() {
            return Err(CantoError::Conflict(format!(
                "a gateway lifecycle operation is in progress; cannot start {label}"
            )));
        }
        if inner.snapshot.lifecycle != crate::control::protocol::GatewayLifecycleState::Running {
            return Err(CantoError::Conflict(format!(
                "gateway is not running (state: {}); cannot start {label}",
                inner.snapshot.lifecycle.as_str()
            )));
        }
        if inner.sing_box_inflight.is_some() {
            return Err(CantoError::Conflict(format!(
                "another sing-box binary operation is already in progress; cannot start {label}"
            )));
        }
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        inner.sing_box_inflight = Some(generation);
        inner.snapshot.sing_box.in_flight = true;
        let (tx, rx) = oneshot::channel();
        Ok((
            SingBoxInflightGuard::new(generation, Arc::clone(&self.inner), tx),
            rx,
        ))
    }
}

async fn await_sing_box_reply(
    rx: oneshot::Receiver<Result<SingBoxUpdateResponse>>,
) -> Result<SingBoxUpdateResponse> {
    rx.await.map_err(|_| {
        CantoError::Process("sing-box binary operation channel closed unexpectedly".to_string())
    })?
}

/// Spawns Phase 1 of an online **binary update**: resolves the release, streams and
/// SHA256-verifies the archive, extracts `<binary>.next`, and validates `<staging> version`
/// and `<staging> check -c <config_path>` without blocking the supervisor loop.
///
/// Cancellation via `shutdown_rx` aborts the HTTP download immediately and drops all RAII
/// temp/staging/in-flight guards.
#[allow(clippy::too_many_arguments)]
pub fn spawn_sing_box_update_staging(
    paths: SingBoxBinaryPaths,
    update_cfg: SingBoxUpdateSettings,
    config_path: PathBuf,
    version_override: Option<String>,
    force: bool,
    client: GitHubReleaseClient,
    control_handle: GatewayControlHandle,
    guard: SingBoxInflightGuard,
    mut shutdown_rx: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let cfg_check = config_path.is_file().then_some(config_path.as_path());
        let outcome = tokio::select! {
            res = stage_release_binary(
                &paths,
                &update_cfg,
                version_override.as_deref(),
                force,
                cfg_check,
                &client,
            ) => Some(res),
            _ = shutdown_rx.wait_for(|&stop| stop) => None,
        };

        let Some(stage_res) = outcome else {
            info!("Cancelled in-flight sing-box binary staging due to shutdown");
            drop(guard);
            return;
        };

        match stage_res {
            Ok(StageOutcome::UpToDate { version, .. }) => {
                let pid = control_handle.snapshot().sing_box_pid;
                let msg = format!("sing-box binary is already at version {version}");
                let has_backup = paths.backup_path().is_ok_and(|p| p.is_file());
                let backup_version = control_handle.snapshot().sing_box.backup_version;
                control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
                    binary_path: paths.display_effective_binary(),
                    managed: paths.is_using_managed(),
                    installed_version: Some(version.clone()),
                    has_backup,
                    backup_version,
                    operation: SingBoxOperation::Update,
                    target_version: Some(version.clone()),
                    outcome: SingBoxUpdateStatus::UpToDate,
                    reason: msg.clone(),
                });
                guard.complete(Ok(SingBoxUpdateResponse {
                    status: SingBoxUpdateStatus::UpToDate,
                    message: msg,
                    previous_version: Some(version.clone()),
                    current_version: Some(version.clone()),
                    target_version: Some(version),
                    restarted_sing_box: false,
                    sing_box_pid: pid,
                }));
            }
            Ok(StageOutcome::Staged(staged)) => {
                let staged = *staged;
                let target_ver = staged.release.version.to_string();
                let prev_ver = staged.previous_version.clone();
                if let Err(err) = control_handle
                    .dispatch_staged_sing_box_switch(PendingSingBoxSwitch { staged, guard })
                    .await
                {
                    warn!(
                        "Failed to deliver staged sing-box binary ({prev_ver:?} -> {target_ver}) to supervisor: {err}"
                    );
                }
            }
            Err(err) => {
                let msg = err.to_string();
                let target_ver = version_override.or_else(|| Some(update_cfg.version.clone()));
                let snap = control_handle.snapshot();
                control_handle.record_sing_box_outcome(SingBoxOutcomeUpdate {
                    binary_path: snap.sing_box.binary_path,
                    managed: snap.sing_box.managed,
                    installed_version: snap.sing_box.installed_version.clone(),
                    has_backup: snap.sing_box.has_backup,
                    backup_version: snap.sing_box.backup_version,
                    operation: SingBoxOperation::Update,
                    target_version: target_ver.clone(),
                    outcome: SingBoxUpdateStatus::Failed,
                    reason: msg.clone(),
                });
                guard.complete(Ok(SingBoxUpdateResponse {
                    status: SingBoxUpdateStatus::Failed,
                    message: msg,
                    previous_version: snap.sing_box.installed_version.clone(),
                    current_version: snap.sing_box.installed_version,
                    target_version: target_ver,
                    restarted_sing_box: false,
                    sing_box_pid: snap.sing_box_pid,
                }));
            }
        }
    })
}

/// Builds a `SingBoxMeta` record when an online swap commits after passing the health window.
pub struct CommittedMetaInput<'a> {
    pub binary_path: &'a std::path::Path,
    pub version: &'a str,
    pub asset_target: &'a str,
    pub sha256: Option<String>,
    pub operation: SingBoxOperation,
    pub backup_version: Option<String>,
    pub backup_sha256: Option<String>,
    pub backup_asset_target: Option<String>,
}

pub fn build_committed_meta(input: CommittedMetaInput<'_>) -> SingBoxMeta {
    SingBoxMeta {
        binary_path: input.binary_path.display().to_string(),
        version: input.version.to_string(),
        asset_target: input.asset_target.to_string(),
        sha256: input.sha256,
        installed_at: now_rfc3339(),
        last_operation: input.operation.as_str().to_string(),
        backup_version: input.backup_version,
        backup_sha256: input.backup_sha256,
        backup_asset_target: input.backup_asset_target,
    }
}
