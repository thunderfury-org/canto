use std::fs;
use tracing::{info, warn};

use crate::cli::{ConfigCommands, RefreshArgs, RefreshTarget};
use crate::config::{
    HttpFetcher, RefreshStatus, RuntimeConfigEngine, RuntimeNetworkHints, Settings,
    extract_runtime_network_hints, load_gateway_config, require_gateway_config,
};
use crate::control::{ControlClient, control_socket_path};
use crate::error::{CantoError, Result};
use crate::network::{CN_IP_CANDIDATE_TIMEOUT, NetworkGuard, update_cn_ip};
use crate::supervisor::ProcessSupervisor;

pub async fn handle_refresh(args: RefreshArgs, settings: Settings) -> Result<()> {
    match args.target {
        RefreshTarget::Source => {
            let client = ControlClient::new(control_socket_path(&settings.canto.work_dir));
            let result = client.refresh_source(args.force).await?;
            match result.status {
                RefreshStatus::Applied => {
                    info!(
                        "source refresh applied (sing-box restarted, pid={}): {}",
                        result
                            .sing_box_pid
                            .map(|p| p.to_string())
                            .unwrap_or_else(|| "unknown".to_string()),
                        result.message
                    );
                    Ok(())
                }
                RefreshStatus::NotModified => {
                    info!("source refresh skipped (not modified): {}", result.message);
                    Ok(())
                }
                RefreshStatus::Unchanged => {
                    info!("source refresh skipped (unchanged): {}", result.message);
                    Ok(())
                }
                RefreshStatus::Failed => Err(CantoError::Config(format!(
                    "source refresh failed (kept current runtime state): {}",
                    result.message
                ))),
            }
        }
        RefreshTarget::CnIp => {
            let client = ControlClient::new(control_socket_path(&settings.canto.work_dir));
            let result = client.refresh_cn_ip(args.force).await?;
            let source = result.active_source_url.as_deref().unwrap_or("none");
            match result.status {
                RefreshStatus::Applied => {
                    info!(
                        "cn_ip refresh applied (cidrs={}, source={source}, nft_updated={}): {}",
                        result.cidr_count, result.updated_nft, result.message
                    );
                    Ok(())
                }
                RefreshStatus::NotModified => {
                    info!(
                        "cn_ip refresh skipped (not modified, cidrs={}, source={source}): {}",
                        result.cidr_count, result.message
                    );
                    Ok(())
                }
                RefreshStatus::Unchanged => {
                    info!(
                        "cn_ip refresh skipped (unchanged, cidrs={}, source={source}): {}",
                        result.cidr_count, result.message
                    );
                    Ok(())
                }
                RefreshStatus::Failed => Err(CantoError::Config(format!(
                    "cn_ip refresh failed (kept current @cnip and cn_ip.txt): {}",
                    result.message
                ))),
            }
        }
        RefreshTarget::Network => {
            let client = ControlClient::new(control_socket_path(&settings.canto.work_dir));
            let result = client.refresh_network(args.force).await?;
            let v4 = result.lan_ipv4_cidrs.join(", ");
            let v6 = result.lan_ipv6_cidrs.join(", ");
            match result.status {
                RefreshStatus::Applied => {
                    info!(
                        "network refresh applied (updated_nft={}, policy_route_repaired={}, lan_ipv4=[{v4}], lan_ipv6=[{v6}]): {}",
                        result.updated_nft, result.policy_route_repaired, result.message
                    );
                    Ok(())
                }
                RefreshStatus::NotModified => {
                    info!(
                        "network refresh skipped (not modified, updated_nft={}, policy_route_repaired={}, lan_ipv4=[{v4}], lan_ipv6=[{v6}]): {}",
                        result.updated_nft, result.policy_route_repaired, result.message
                    );
                    Ok(())
                }
                RefreshStatus::Unchanged => {
                    info!(
                        "network refresh unchanged (updated_nft={}, policy_route_repaired={}, lan_ipv4=[{v4}], lan_ipv6=[{v6}]): {}",
                        result.updated_nft, result.policy_route_repaired, result.message
                    );
                    Ok(())
                }
                RefreshStatus::Failed => Err(CantoError::Config(format!(
                    "network refresh failed (kept current rules and sing-box running): {}",
                    result.message
                ))),
            }
        }
    }
}

pub async fn handle_config(cmd: ConfigCommands, settings: Settings) -> Result<()> {
    match cmd {
        ConfigCommands::Init { path } => {
            let toml_str = settings.to_toml_string()?;
            fs::write(&path, toml_str)?;
            info!(
                "Generated default bootstrap configuration file at: {}",
                path.display()
            );
            Ok(())
        }
        ConfigCommands::Generate { output } => {
            let gateway = require_gateway_config(&settings.canto.work_dir)?;
            let engine =
                RuntimeConfigEngine::from_gateway_config(&settings.canto.work_dir, &gateway)?;
            let path = engine.export_overlay(output.as_deref()).await?;
            info!("Generated runtime configuration at: {}", path.display());
            Ok(())
        }
        ConfigCommands::Check { config } => {
            let gateway = require_gateway_config(&settings.canto.work_dir)?;
            let supervisor = ProcessSupervisor::new(
                gateway.singbox.binary.clone(),
                gateway.singbox.config_path.clone(),
                settings.canto.work_dir.clone(),
            );
            if let Some(target) = config.as_deref() {
                supervisor.check_config(Some(target))
            } else {
                let engine =
                    RuntimeConfigEngine::from_gateway_config(&settings.canto.work_dir, &gateway)?;
                engine.export_overlay(None).await?;
                supervisor.check_config(None)
            }
        }
        ConfigCommands::DumpNft => {
            let gateway = require_gateway_config(&settings.canto.work_dir)?;
            let hints = read_runtime_hints(&gateway.singbox.config_path).unwrap_or_else(|| {
                info!("runtime config not found or unreadable; dump omits runtime hints");
                RuntimeNetworkHints::default()
            });
            let ruleset = NetworkGuard::dump_ruleset_with_web_port(
                &gateway.network,
                &settings.canto.work_dir,
                &hints,
                crate::network::protected_web_port(&settings.web),
            )?;
            print!("{ruleset}");
            Ok(())
        }
        ConfigCommands::UpdateCnIp { force } => {
            let gateway = require_gateway_config(&settings.canto.work_dir)?;
            let report = update_cn_ip(
                &settings.canto.work_dir,
                &gateway.network.cn_ip_urls,
                force,
                &HttpFetcher::default().with_timeout(CN_IP_CANDIDATE_TIMEOUT),
            )
            .await?;
            let source = report.active_source_url.as_deref().unwrap_or("none");
            match report.status {
                RefreshStatus::Applied => info!(
                    "cn_ip.txt updated (applied, cidrs={}, source={source}): {}; send SIGHUP to a running canto process (or use `canto refresh cn-ip`) to apply immediately",
                    report.cidr_count, report.message
                ),
                RefreshStatus::NotModified => info!(
                    "cn_ip.txt update skipped (not modified, cidrs={}, source={source}): {}",
                    report.cidr_count, report.message
                ),
                RefreshStatus::Unchanged => info!(
                    "cn_ip.txt update skipped (unchanged, cidrs={}, source={source}): {}",
                    report.cidr_count, report.message
                ),
                RefreshStatus::Failed => return Err(CantoError::Config(report.message)),
            }
            Ok(())
        }
    }
}

pub fn handle_clean_network(settings: Settings) -> Result<()> {
    let network = match load_gateway_config(&settings.canto.work_dir) {
        Ok(Some(cfg)) => cfg.network,
        Ok(None) => crate::config::NetworkSettings::default(),
        Err(e) => {
            warn!("Failed to read gateway.json ({e}); cleaning with default network settings");
            crate::config::NetworkSettings::default()
        }
    };
    NetworkGuard::teardown_manual(&network)
}

pub(crate) fn read_runtime_hints(path: &std::path::Path) -> Option<RuntimeNetworkHints> {
    let value = crate::config::read_runtime_json(path)?;
    Some(extract_runtime_network_hints(&value))
}
