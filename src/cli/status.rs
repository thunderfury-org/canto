use tracing::{error, info, warn};

use crate::cli::commands::{read_runtime_hints, read_runtime_json};
use crate::cli::{log_live_sing_box_status, log_offline_sing_box_status};
use crate::config::{
    GatewayConfig, PortsFilter, RuntimeConfigEngine, Settings, has_sniff_rule, load_gateway_config,
    read_source_cache_meta, require_gateway_config, source_cache_meta_path,
};
use crate::control::{
    ControlClient, GatewayLifecycleState, GatewayStatusSnapshot, RefreshTrigger,
    control_socket_path,
};
use crate::error::Result;
use crate::network::{
    check_bridge_nf_tproxy_warning, check_fw4_syn_flood_warning, cn_ip_meta_path, cn_ip_path,
    read_cn_ip_file, read_cn_ip_meta, resolve_dns_bypass_gids, resolve_lan_cidrs,
    resolve_lan_ipv6_cidrs,
};
use crate::singbox::probe_version_label;
use crate::supervisor::ProcessSupervisor;

pub async fn handle_status(settings: Settings) -> Result<()> {
    info!("Checking canto environment status...");

    let pure_studio = settings.web.enabled && settings.web.studio && !settings.web.gateway;
    let gateway_opt = if pure_studio {
        load_gateway_config(&settings.canto.work_dir).ok().flatten()
    } else if settings.web.enabled && settings.web.gateway {
        load_gateway_config(&settings.canto.work_dir)?
    } else {
        Some(require_gateway_config(&settings.canto.work_dir)?)
    };

    log_web_status(&settings);

    let Some(gateway) = gateway_opt else {
        if pure_studio {
            info!("gateway: Disabled (pure Web Studio mode)");
        } else {
            info!("gateway: Uninitialized (work_dir/gateway.json not found)");
        }
        return Ok(());
    };

    let client = ControlClient::new(control_socket_path(&settings.canto.work_dir));
    let mut live_status_shown = false;
    match client.status_if_running().await {
        Ok(Some(snapshot)) => {
            log_live_gateway_status(&snapshot);
            live_status_shown = true;
            if let Some(config) = read_runtime_json(&gateway.singbox.config_path)
                && !has_sniff_rule(&config)
            {
                warn!(
                    "sing-box runtime config route.rules has no action=\"sniff\" rule; domain routing and FakeIP reversal may be incomplete"
                );
            }
        }
        Ok(None) => {
            info!("gateway: Not running");
            log_cached_source_meta(&settings.canto.work_dir);
            log_cached_cn_ip_meta(&settings.canto.work_dir);
            probe_offline_source(&settings.canto.work_dir, &gateway).await;
        }
        Err(e) => {
            warn!(
                "gateway control socket query failed ({e}); gateway may still be running, skipping upstream source probe"
            );
            log_cached_source_meta(&settings.canto.work_dir);
            log_cached_cn_ip_meta(&settings.canto.work_dir);
        }
    }

    let supervisor = ProcessSupervisor::new(
        gateway.singbox.binary.clone(),
        gateway.singbox.config_path.clone(),
        settings.canto.work_dir.clone(),
    );

    if !live_status_shown {
        match supervisor.verify_binary() {
            Ok(probe) => {
                let paths = supervisor.binary_paths();
                info!(
                    "sing-box binary: Available ({}, managed={}, managed_path={}, version={})",
                    paths.display_effective_binary(),
                    paths.is_using_managed(),
                    paths.managed_path().display(),
                    probe_version_label(&probe)
                );
            }
            Err(e) => error!("sing-box binary: Missing or unusable ({e})"),
        }
        log_offline_sing_box_status(&settings.canto.work_dir, &gateway);
    }

    log_gateway_diagnostics(&settings.canto.work_dir, &gateway, &supervisor);
    Ok(())
}

fn log_web_status(settings: &Settings) {
    if settings.web.enabled {
        info!(
            "web console: Enabled (http://{}, studio={}, gateway={}, wan_access={}, token={})",
            settings.web.listen,
            settings.web.studio,
            settings.web.gateway,
            settings.web.wan_access,
            if settings.web.admin_token.is_empty() {
                "none"
            } else {
                "configured"
            }
        );
        info!(
            "web console public url: {}",
            settings.web.resolve_public_url()
        );
    } else {
        info!("web console: Disabled");
    }
}

fn log_gateway_diagnostics(
    work_dir: &std::path::Path,
    gateway: &GatewayConfig,
    supervisor: &ProcessSupervisor,
) {
    if gateway.singbox.config_path.exists() {
        info!(
            "runtime config: Found ({})",
            gateway.singbox.config_path.display()
        );
        if let Some(hints) = read_runtime_hints(&gateway.singbox.config_path) {
            info!("fakeip_ipv4: {:?}", hints.fakeip_ipv4);
            info!("clash_api_port: {:?}", hints.clash_api_port);
        }
        let _ = supervisor.check_config(None);
    } else {
        info!(
            "runtime config: Not generated yet ({})",
            gateway.singbox.config_path.display()
        );
    }

    info!(
        "hosts overlay: enabled={}, paths={:?}",
        gateway.singbox.hosts_enabled, gateway.singbox.hosts_paths
    );
    info!(
        "clash_api_listen override: {}",
        gateway
            .singbox
            .clash_api_listen
            .as_deref()
            .unwrap_or("none")
    );
    info!("capture: tproxy");
    info!("bypass_cn: {}", gateway.network.bypass_cn);
    info!(
        "cn_ip_refresh_interval_secs: {}",
        gateway.network.cn_ip_refresh_interval_secs
    );
    if gateway.network.cn_ip_urls.is_empty() {
        info!("cn_ip_urls: built-in defaults");
    } else {
        info!("cn_ip_urls: {:?}", gateway.network.cn_ip_urls);
    }
    info!("rule_priority: {}", gateway.network.rule_priority);
    info!("tproxy fwmark: {:#x}", gateway.network.fwmark);
    info!("sing-box routing mark: {:#x}", gateway.network.routing_mark);
    info!("bypass_marks: {:?}", gateway.network.bypass_marks);
    info!(
        "proxy scope: lan={}, local={}, docker={}, docker_cidrs={:?}",
        gateway.network.lan,
        gateway.network.local,
        gateway.network.docker,
        gateway.network.docker_cidrs
    );
    let ports_str = match &gateway.network.ports {
        PortsFilter::Common => "common".to_string(),
        PortsFilter::All => "all".to_string(),
        PortsFilter::Custom(ports) => format!("{ports:?}"),
    };
    info!(
        "proxy traffic: tcp={}, udp={}, ports={}",
        gateway.network.tcp, gateway.network.udp, ports_str
    );
    match resolve_lan_cidrs(&gateway.network.lan_cidrs) {
        Ok(cidrs) => info!("LAN CIDRs: {}", cidrs.join(", ")),
        Err(e) => error!("LAN CIDRs: {e}"),
    }
    match resolve_lan_ipv6_cidrs(&gateway.network.lan_ipv6_cidrs) {
        Ok(cidrs) => info!("LAN IPv6 CIDRs: {}", cidrs.join(", ")),
        Err(e) => error!("LAN IPv6 CIDRs: {e}"),
    }
    info!(
        "dns_bypass_gids: {:?}",
        resolve_dns_bypass_gids(&gateway.network.dns_bypass_gids)
    );
    if let Some(warning) = check_fw4_syn_flood_warning(gateway.network.fwmark) {
        warn!("{warning}");
    }
    if let Some(warning) =
        check_bridge_nf_tproxy_warning(gateway.network.lan, gateway.network.docker)
    {
        warn!("{warning}");
    }
    if gateway.network.bypass_cn {
        let path = cn_ip_path(work_dir);
        match read_cn_ip_file(work_dir) {
            Ok(Some(cidrs)) => info!("cn_ip.txt: {} IPv4 CIDRs ({})", cidrs.len(), path.display()),
            Ok(None) => info!(
                "cn_ip.txt: missing ({}); will download on run",
                path.display()
            ),
            Err(e) => error!("cn_ip.txt: {e}"),
        }
    }
}

fn format_live_gateway_line(snapshot: &GatewayStatusSnapshot) -> String {
    let label = match snapshot.lifecycle {
        GatewayLifecycleState::Running => "Running",
        GatewayLifecycleState::Stopped => "Stopped",
        GatewayLifecycleState::Uninitialized => "Uninitialized",
        GatewayLifecycleState::Error => "Error",
    };
    format!(
        "gateway: {label} (pid={}, started_at={})",
        snapshot.gateway_pid, snapshot.started_at
    )
}

fn log_live_gateway_status(snapshot: &GatewayStatusSnapshot) {
    info!("{}", format_live_gateway_line(snapshot));
    if let Some(ref err) = snapshot.last_error {
        error!("gateway last_error: {err}");
    }
    info!(
        "sing-box process: pid={}",
        snapshot
            .sing_box_pid
            .map(|p| p.to_string())
            .unwrap_or_else(|| "none".to_string())
    );
    let src = &snapshot.source;
    info!(
        "sing-box source: {} (kind={}, startup={})",
        src.locator,
        src.kind.as_str(),
        src.startup_source.as_str()
    );
    if let Some(ref err) = src.startup_fallback_error {
        warn!("startup cache fallback reason: {err}");
    }
    info!(
        "source refresh: interval_secs={}, schedule_mode={}, in_flight={}, consecutive_failures={}",
        src.refresh_interval_secs,
        src.schedule_mode.as_str(),
        src.in_flight,
        src.consecutive_failures
    );
    info!(
        "source refresh timestamps: last_attempt={}, last_trigger={}, last_success={}, last_applied={}, next_refresh={}",
        src.last_attempt_at.as_deref().unwrap_or("none"),
        src.last_trigger
            .map(RefreshTrigger::as_str)
            .unwrap_or("none"),
        src.last_success_at.as_deref().unwrap_or("none"),
        src.last_applied_at.as_deref().unwrap_or("none"),
        src.next_refresh_at.as_deref().unwrap_or("none")
    );
    if let Some(outcome) = src.last_outcome {
        info!(
            "source refresh last outcome: {} ({})",
            outcome.as_str(),
            src.last_reason.as_deref().unwrap_or("")
        );
    }
    let cn = &snapshot.cn_ip;
    info!(
        "cn_ip: enabled={}, cidrs={}, active_source={}, configured_sources={:?}",
        cn.enabled,
        cn.cidr_count,
        cn.active_source_url.as_deref().unwrap_or("none"),
        cn.configured_sources
    );
    info!(
        "cn_ip refresh: interval_secs={}, schedule_mode={}, in_flight={}, consecutive_failures={}",
        cn.refresh_interval_secs,
        cn.schedule_mode.as_str(),
        cn.in_flight,
        cn.consecutive_failures
    );
    info!(
        "cn_ip refresh timestamps: last_attempt={}, last_trigger={}, last_success={}, last_applied={}, next_refresh={}",
        cn.last_attempt_at.as_deref().unwrap_or("none"),
        cn.last_trigger
            .map(RefreshTrigger::as_str)
            .unwrap_or("none"),
        cn.last_success_at.as_deref().unwrap_or("none"),
        cn.last_applied_at.as_deref().unwrap_or("none"),
        cn.next_refresh_at.as_deref().unwrap_or("none")
    );
    if let Some(outcome) = cn.last_outcome {
        info!(
            "cn_ip refresh last outcome: {} ({})",
            outcome.as_str(),
            cn.last_reason.as_deref().unwrap_or("")
        );
    } else if let Some(ref reason) = cn.last_reason {
        info!("cn_ip refresh note: {reason}");
    }
    log_live_sing_box_status(&snapshot.sing_box);
}

fn log_cached_cn_ip_meta(work_dir: &std::path::Path) {
    let meta_path = cn_ip_meta_path(work_dir);
    if let Some(meta) = read_cn_ip_meta(&meta_path) {
        info!(
            "cn_ip meta: source_url={}, etag={}, last_modified={}, updated_at={}, cidr_count={}, content_hash={}",
            meta.source_url,
            meta.validators.etag.as_deref().unwrap_or("none"),
            meta.validators.last_modified.as_deref().unwrap_or("none"),
            meta.updated_at,
            meta.cidr_count,
            meta.content_hash
        );
    }
}

fn log_cached_source_meta(work_dir: &std::path::Path) {
    let meta_path = source_cache_meta_path(work_dir);
    if let Some(meta) = read_source_cache_meta(&meta_path) {
        info!(
            "source cache meta: url={}, etag={}, last_modified={}, cached_at={}, last_applied_at={}",
            meta.source_url,
            meta.validators.etag.as_deref().unwrap_or("none"),
            meta.validators.last_modified.as_deref().unwrap_or("none"),
            meta.cached_at,
            meta.last_applied_at
        );
    }
}

async fn probe_offline_source(work_dir: &std::path::Path, gateway: &GatewayConfig) {
    match RuntimeConfigEngine::from_gateway_config(work_dir, gateway) {
        Ok(engine) => match engine.obtain_raw_source().await {
            Ok(raw) => {
                info!("sing-box source: Available ({})", engine.locator());
                if !has_sniff_rule(&raw) {
                    warn!(
                        "sing-box source route.rules has no action=\"sniff\" rule; domain routing and FakeIP reversal may be incomplete"
                    );
                }
            }
            Err(e) => error!("sing-box source: Unavailable ({}: {e})", engine.locator()),
        },
        Err(e) => error!("sing-box source: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{SourceLocator, StartupLoadSource};
    use crate::control::{
        GatewayControlHandle, InitialCnIpStatusConfig, InitialLifecycleConfig,
        InitialSingBoxStatusConfig, InitialStatusConfig,
    };

    fn snapshot_for_lifecycle(
        lifecycle: GatewayLifecycleState,
        last_error: Option<&str>,
    ) -> GatewayStatusSnapshot {
        let (handle, _rx) = GatewayControlHandle::new_with_lifecycle(InitialLifecycleConfig {
            lifecycle,
            last_error: last_error.map(str::to_string),
            network_capture_active: lifecycle == GatewayLifecycleState::Running,
            clash_api_ui_url: None,
            status: InitialStatusConfig {
                locator: SourceLocator::parse("https://example.com/sub").unwrap(),
                startup_source: StartupLoadSource::File,
                startup_fallback_error: None,
                source_interval: None,
                cn_ip: InitialCnIpStatusConfig::disabled(Vec::new(), "gateway is not running"),
                sing_box: InitialSingBoxStatusConfig::default(),
            },
        });
        handle.snapshot()
    }

    #[test]
    fn test_format_live_gateway_line_all_lifecycle_states() {
        let cases = [
            (GatewayLifecycleState::Running, "Running", None),
            (GatewayLifecycleState::Stopped, "Stopped", None),
            (GatewayLifecycleState::Uninitialized, "Uninitialized", None),
            (GatewayLifecycleState::Error, "Error", Some("boom")),
        ];

        for (lifecycle, expected_label, last_error) in cases {
            let snapshot = snapshot_for_lifecycle(lifecycle, last_error);
            let line = format_live_gateway_line(&snapshot);
            assert_eq!(
                line,
                format!(
                    "gateway: {expected_label} (pid={}, started_at={})",
                    snapshot.gateway_pid, snapshot.started_at
                )
            );
            assert_eq!(snapshot.last_error.as_deref(), last_error);
        }
    }
}
