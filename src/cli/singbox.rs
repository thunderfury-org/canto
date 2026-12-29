use tracing::info;

use crate::cli::SingboxCommands;
use crate::config::{GatewayConfig, Settings, require_gateway_config};
use crate::control::{
    ControlClient, SingBoxObservabilitySnapshot, SingBoxOperation, SingBoxUpdateStatus,
    control_socket_path, is_control_socket_active,
};
use crate::error::{CantoError, Result};
use crate::singbox::{
    GitHubReleaseClient, MIN_SINGBOX_VERSION, SingBoxVersion, check_sing_box, install_offline,
    probe_optional_binary, probe_version_label, read_sing_box_meta, resolve_binary_paths,
    resolve_display_target, rollback_offline, sing_box_meta_path,
};

pub async fn handle_singbox(cmd: SingboxCommands, settings: Settings) -> Result<()> {
    let gateway = require_gateway_config(&settings.canto.work_dir)?;
    gateway.singbox.update.validate()?;
    let paths = resolve_binary_paths(&gateway.singbox.binary, &settings.canto.work_dir);
    let socket_path = control_socket_path(&settings.canto.work_dir);

    match cmd {
        SingboxCommands::Check { version } => {
            let client = GitHubReleaseClient::new(gateway.singbox.update.api_base_url.as_deref())?;
            let report =
                check_sing_box(&paths, &gateway.singbox.update, version.as_deref(), &client)
                    .await?;
            info!(
                "sing-box binary: {} (managed={}, installed={}, version_spec={}, target={}, asset={})",
                report.binary_path,
                report.managed,
                report.installed_version.as_deref().unwrap_or("missing"),
                report.version_spec,
                report.target_version,
                report.asset_name
            );
            if report.up_to_date {
                info!("sing-box status: up_to_date ({})", report.target_version);
            } else {
                info!(
                    "sing-box status: update available ({} -> {})",
                    report.installed_version.as_deref().unwrap_or("missing"),
                    report.target_version
                );
            }
            Ok(())
        }
        SingboxCommands::Install {
            version,
            force,
            skip_config_check,
        } => {
            if is_control_socket_active(&socket_path).await? {
                return Err(CantoError::Conflict(format!(
                    "canto gateway is currently running (control socket '{}' is active); use `canto singbox update` for safe online binary update",
                    socket_path.display()
                )));
            }
            let client = GitHubReleaseClient::new(gateway.singbox.update.api_base_url.as_deref())?;
            let outcome = install_offline(
                &paths,
                &gateway.singbox.update,
                &settings.canto.work_dir,
                &gateway.singbox.config_path,
                version.as_deref(),
                force,
                skip_config_check,
                &client,
            )
            .await?;
            if outcome.up_to_date {
                info!(
                    "sing-box binary up_to_date ({}): {}",
                    outcome.current_version,
                    outcome.binary_path.display()
                );
            } else {
                info!(
                    "sing-box binary installed ({} -> {}, target={}): {}",
                    outcome.previous_version.as_deref().unwrap_or("none"),
                    outcome.current_version,
                    outcome.asset_target,
                    outcome.binary_path.display()
                );
            }
            Ok(())
        }
        SingboxCommands::Update { version, force } => {
            let client = ControlClient::new(socket_path);
            let result = client.update_sing_box(version, force).await?;
            log_update_response("update", &result)
        }
        SingboxCommands::Rollback { offline } => {
            if offline {
                if is_control_socket_active(&socket_path).await? {
                    return Err(CantoError::Conflict(format!(
                        "canto gateway is currently running (control socket '{}' is active); run `canto singbox rollback` without --offline",
                        socket_path.display()
                    )));
                }
                let outcome = rollback_offline(
                    &paths,
                    &settings.canto.work_dir,
                    &gateway.singbox.config_path,
                )?;
                info!(
                    "sing-box binary rolled back offline ({} -> {}): {}",
                    outcome.previous_version.as_deref().unwrap_or("unknown"),
                    outcome.restored_version,
                    outcome.binary_path.display()
                );
                Ok(())
            } else {
                let client = ControlClient::new(socket_path);
                let result = client.rollback_sing_box().await?;
                log_update_response("rollback", &result)
            }
        }
    }
}

fn log_update_response(action: &str, result: &crate::control::SingBoxUpdateResponse) -> Result<()> {
    match result.status {
        SingBoxUpdateStatus::Applied => {
            info!(
                "sing-box {action} applied ({} -> {}, pid={}): {}",
                result.previous_version.as_deref().unwrap_or("unknown"),
                result.current_version.as_deref().unwrap_or("unknown"),
                result
                    .sing_box_pid
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "none".to_string()),
                result.message
            );
            Ok(())
        }
        SingBoxUpdateStatus::UpToDate => {
            info!(
                "sing-box {action} skipped (up_to_date, version={}): {}",
                result.current_version.as_deref().unwrap_or("unknown"),
                result.message
            );
            Ok(())
        }
        SingBoxUpdateStatus::RolledBack => Err(CantoError::Process(format!(
            "sing-box {action} rolled_back ({} -> {}): {}",
            result.target_version.as_deref().unwrap_or("unknown"),
            result.current_version.as_deref().unwrap_or("unknown"),
            result.message
        ))),
        SingBoxUpdateStatus::Failed => Err(CantoError::Process(format!(
            "sing-box {action} failed: {}",
            result.message
        ))),
    }
}

/// Logs the live `GatewayStatusSnapshot.sing_box` section without issuing any HTTP requests.
pub fn log_live_sing_box_status(sb: &SingBoxObservabilitySnapshot) {
    info!(
        "sing-box binary: {} (managed={}, installed={}, version_spec={}, target={}, keep_backup={}, has_backup={}, backup_version={}, in_flight={})",
        sb.binary_path,
        sb.managed,
        sb.installed_version.as_deref().unwrap_or("unknown"),
        sb.version_spec,
        sb.asset_target,
        sb.keep_backup,
        sb.has_backup,
        sb.backup_version.as_deref().unwrap_or("none"),
        sb.in_flight
    );
    if sb.last_operation.is_some() || sb.last_outcome.is_some() {
        info!(
            "sing-box last operation: at={}, op={}, target={}, outcome={} ({})",
            sb.last_operation_at.as_deref().unwrap_or("none"),
            sb.last_operation
                .map(SingBoxOperation::as_str)
                .unwrap_or("none"),
            sb.last_target_version.as_deref().unwrap_or("none"),
            sb.last_outcome
                .map(SingBoxUpdateStatus::as_str)
                .unwrap_or("none"),
            sb.last_reason.as_deref().unwrap_or("")
        );
    }
    match sb.installed_version.as_deref().map(SingBoxVersion::parse) {
        Some(Ok(ver)) if ver < MIN_SINGBOX_VERSION => {
            tracing::warn!(
                "Existing sing-box binary '{}' is version {ver}, below recommended {MIN_SINGBOX_VERSION}+; compatibility will be determined by `sing-box check`",
                sb.binary_path
            );
        }
        Some(Err(_)) | None => {
            tracing::warn!(
                "Could not parse SemVer from running sing-box binary '{}' ({:?}); compatibility will be determined by `sing-box check`",
                sb.binary_path,
                sb.installed_version
            );
        }
        Some(Ok(_)) => {}
    }
}

/// Logs offline sing-box binary metadata and local version probe without querying GitHub.
pub fn log_offline_sing_box_status(work_dir: &std::path::Path, gateway: &GatewayConfig) {
    let paths = resolve_binary_paths(&gateway.singbox.binary, work_dir);
    let backup = paths.backup_path().ok();
    let has_backup = backup.as_ref().is_some_and(|p| p.is_file());
    let backup_ver = backup
        .as_deref()
        .and_then(probe_optional_binary)
        .map(|p| probe_version_label(&p));
    let meta = read_sing_box_meta(&sing_box_meta_path(work_dir));
    info!(
        "sing-box update policy: version_spec={}, auto_download={}, keep_backup={}, target={}, has_backup={}, backup_version={}",
        gateway.singbox.update.version,
        gateway.singbox.update.auto_download,
        gateway.singbox.update.keep_backup,
        resolve_display_target(gateway.singbox.update.target.as_deref()),
        has_backup,
        backup_ver.as_deref().unwrap_or("none")
    );
    if let Some(meta) = meta {
        info!(
            "sing-box meta: version={}, target={}, installed_at={}, last_operation={}, binary_path={}",
            meta.version,
            meta.asset_target,
            meta.installed_at,
            meta.last_operation,
            meta.binary_path
        );
    }
}
