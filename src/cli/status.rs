use tracing::{error, info, warn};

use crate::cli::{log_live_sing_box_status, log_offline_sing_box_status};
use crate::config::{
    GatewayConfig, Ipv6Policy, PortsFilter, RuntimeConfigEngine, Settings, WebSettings,
    load_gateway_config, read_runtime_json, read_source_cache_meta, require_gateway_config,
    source_cache_meta_path,
};
use crate::control::{
    ControlClient, GatewayLifecycleState, GatewayStatusSnapshot, RecoveryTrigger, RefreshTrigger,
    control_socket_path,
};
use crate::error::Result;
use crate::network::{
    GatewayDiagnosticsInput, cidr_sets_equal, cn_ip_meta_path, cn_ip_path, cn_ipv6_meta_path,
    cn_ipv6_path, collect_gateway_diagnostics, read_cn_ip_file, read_cn_ip_meta, read_cn_ipv6_file,
};
use crate::singbox::probe_version_label;
use crate::supervisor::ProcessSupervisor;

pub async fn handle_status(settings: Settings) -> Result<()> {
    info!("Checking canto environment status...");

    let pure_studio = settings.web.enabled && settings.web.studio && !settings.web.gateway;
    let gateway_opt = if pure_studio {
        None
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
    let mut live_capture_active = None;
    let mut live_applied_lan: Option<(Vec<String>, Vec<String>)> = None;
    match client.status_if_running().await {
        Ok(Some(snapshot)) => {
            live_capture_active = Some(snapshot.network_capture_active);
            if snapshot.network.enabled {
                live_applied_lan = Some((
                    snapshot.network.applied_lan_ipv4_cidrs.clone(),
                    snapshot.network.applied_lan_ipv6_cidrs.clone(),
                ));
            }
            log_live_gateway_status(&snapshot);
            live_status_shown = true;
        }
        Ok(None) => {
            info!("gateway: Not running");
            log_cached_source_meta(&settings.canto.work_dir);
            log_cached_cn_ip_meta(&settings.canto.work_dir, gateway.network.ipv6);
            probe_offline_source(&settings.canto.work_dir, &gateway).await;
        }
        Err(e) => {
            warn!(
                "gateway control socket query failed ({e}); gateway may still be running, skipping upstream source probe"
            );
            log_cached_source_meta(&settings.canto.work_dir);
            log_cached_cn_ip_meta(&settings.canto.work_dir, gateway.network.ipv6);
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

    log_gateway_diagnostics(
        &settings.canto.work_dir,
        &gateway,
        &settings.web,
        &supervisor,
        live_capture_active.unwrap_or(gateway.network.enabled),
        live_applied_lan.as_ref(),
    );
    Ok(())
}

fn log_web_status(settings: &Settings) {
    if settings.web.enabled {
        let token_configured =
            crate::web::auth_store::AuthStore::load(settings.canto.work_dir.clone(), &settings.web)
                .is_password_configured();
        info!(
            "web console: Enabled (http://{}, studio={}, gateway={}, wan_access={}, token={})",
            settings.web.listen,
            settings.web.studio,
            settings.web.gateway,
            settings.web.wan_access,
            if token_configured {
                "configured"
            } else {
                "none"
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
    web_settings: &WebSettings,
    supervisor: &ProcessSupervisor,
    network_capture_active: bool,
    live_applied_lan: Option<&(Vec<String>, Vec<String>)>,
) {
    let runtime_json = if gateway.singbox.config_path.exists() {
        info!(
            "runtime config: Found ({})",
            gateway.singbox.config_path.display()
        );
        let parsed = read_runtime_json(&gateway.singbox.config_path);
        let _ = supervisor.check_config(None);
        parsed
    } else {
        info!(
            "runtime config: Not generated yet ({})",
            gateway.singbox.config_path.display()
        );
        None
    };

    let diag = collect_gateway_diagnostics(GatewayDiagnosticsInput {
        config: gateway,
        web_settings,
        runtime_json: runtime_json.as_ref(),
        network_capture_active,
    });

    if runtime_json.is_some() {
        info!("fakeip_ipv4: {:?}", diag.fakeip_ipv4);
        info!("fakeip_ipv6: {:?}", diag.fakeip_ipv6);
        info!("clash_api_port: {:?}", diag.clash_api_port);
        info!("clash_api_protected: {}", diag.clash_api_protected);
        info!("web_port_protected: {}", diag.web_port_protected);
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
    info!("ipv6_policy: {}", gateway.network.ipv6.as_str());
    info!("startup_delay_secs: {}", gateway.startup_delay_secs);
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
    if gateway.network.ipv6 != Ipv6Policy::Passthrough {
        if gateway.network.cn_ipv6_urls.is_empty() {
            info!("cn_ipv6_urls: built-in defaults");
        } else {
            info!("cn_ipv6_urls: {:?}", gateway.network.cn_ipv6_urls);
        }
    }
    info!("rule_priority: {}", gateway.network.rule_priority);
    info!("tproxy fwmark: {:#x}", gateway.network.fwmark);
    info!("sing-box routing mark: {:#x}", gateway.network.routing_mark);
    info!("bypass_marks: {:?}", gateway.network.bypass_marks);
    info!(
        "proxy scope: lan={}, local={}, docker={}, docker_cidrs={:?}, docker_ipv6_cidrs={:?}",
        diag.capture_intent.lan,
        diag.capture_intent.local,
        diag.capture_intent.docker,
        gateway.network.docker_cidrs,
        gateway.network.docker_ipv6_cidrs
    );
    let ports_str = match &diag.capture_intent.ports {
        PortsFilter::Common => "common".to_string(),
        PortsFilter::All => "all".to_string(),
        PortsFilter::Custom(ports) => format!("{ports:?}"),
    };
    info!(
        "proxy traffic: tcp={}, udp={}, ports={}",
        diag.capture_intent.tcp, diag.capture_intent.udp, ports_str
    );
    info!(
        "tools: nft_available={}, ip_available={}",
        diag.nft_available, diag.ip_available
    );
    info!("LAN CIDRs: {}", diag.lan_ipv4_cidrs.join(", "));
    info!("LAN IPv6 CIDRs: {}", diag.lan_ipv6_cidrs.join(", "));
    if let Some((applied_v4, applied_v6)) = live_applied_lan {
        if !cidr_sets_equal(&diag.lan_ipv4_cidrs, applied_v4) {
            warn!(
                "LAN IPv4 topology drift detected: live=[{}], applied=[{}]; run `canto refresh network` to reconcile",
                diag.lan_ipv4_cidrs.join(", "),
                applied_v4.join(", ")
            );
        }
        if !cidr_sets_equal(&diag.lan_ipv6_cidrs, applied_v6) {
            warn!(
                "LAN IPv6 topology drift detected: live=[{}], applied=[{}]; run `canto refresh network` to reconcile",
                diag.lan_ipv6_cidrs.join(", "),
                applied_v6.join(", ")
            );
        }
    }
    info!("dns_bypass_gids: {:?}", diag.dns_bypass_gids);
    if let Some(warning) = diag.missing_sniff_warning {
        warn!("{}", warning.message);
    }
    if let Some(warning) = diag.fw4_syn_flood_warning {
        warn!("{}", warning.message);
    }
    if let Some(warning) = diag.br_netfilter_warning {
        warn!("{}", warning.message);
    }
    if let Some(warning) = diag.ipv6_forwarding_warning {
        warn!("{}", warning.message);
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
        if gateway.network.ipv6 != Ipv6Policy::Passthrough {
            let v6_path = cn_ipv6_path(work_dir);
            match read_cn_ipv6_file(work_dir) {
                Ok(Some(cidrs)) => info!(
                    "cn_ipv6.txt: {} IPv6 CIDRs ({})",
                    cidrs.len(),
                    v6_path.display()
                ),
                Ok(None) => info!(
                    "cn_ipv6.txt: missing ({}); will download on run",
                    v6_path.display()
                ),
                Err(e) => error!("cn_ipv6.txt: {e}"),
            }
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

fn format_live_recovery_line(snapshot: &GatewayStatusSnapshot) -> String {
    let rec = &snapshot.recovery;
    format!(
        "gateway recovery: mode={}, startup_delay_secs={}, in_flight={}, consecutive_failures={}, last_attempt={}, next_attempt={}, last_trigger={}",
        rec.mode.as_str(),
        rec.startup_delay_secs,
        rec.in_flight,
        rec.consecutive_failures,
        rec.last_attempt_at.as_deref().unwrap_or("none"),
        rec.next_attempt_at.as_deref().unwrap_or("none"),
        rec.last_trigger
            .map(RecoveryTrigger::as_str)
            .unwrap_or("none"),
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
    info!("{}", format_live_recovery_line(snapshot));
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
    let cn6 = &cn.ipv6;
    info!(
        "cn_ipv6: enabled={}, cidrs={}, active_source={}, last_applied={}, configured_sources={:?}",
        cn6.enabled,
        cn6.cidr_count,
        cn6.active_source_url.as_deref().unwrap_or("none"),
        cn6.last_applied_at.as_deref().unwrap_or("none"),
        cn6.configured_sources
    );
    if let Some(outcome) = cn6.last_outcome {
        info!(
            "cn_ipv6 refresh last outcome: {} ({})",
            outcome.as_str(),
            cn6.last_reason.as_deref().unwrap_or("")
        );
    } else if let Some(ref reason) = cn6.last_reason {
        info!("cn_ipv6 refresh note: {reason}");
    }
    let net = &snapshot.network;
    info!(
        "network: enabled={}, watcher_active={}, in_flight={}, applied_lan_ipv4=[{}], applied_lan_ipv6=[{}]",
        net.enabled,
        net.watcher_active,
        net.in_flight,
        net.applied_lan_ipv4_cidrs.join(", "),
        net.applied_lan_ipv6_cidrs.join(", ")
    );
    info!(
        "network refresh timestamps: last_attempt={}, last_trigger={}, last_success={}, last_applied={}, nft_updated={}, policy_route_repaired={}",
        net.last_attempt_at.as_deref().unwrap_or("none"),
        net.last_trigger
            .map(RefreshTrigger::as_str)
            .unwrap_or("none"),
        net.last_success_at.as_deref().unwrap_or("none"),
        net.last_applied_at.as_deref().unwrap_or("none"),
        net.last_nft_updated,
        net.last_policy_route_repaired
    );
    if let Some(outcome) = net.last_outcome {
        info!(
            "network refresh last outcome: {} ({})",
            outcome.as_str(),
            net.last_reason.as_deref().unwrap_or("")
        );
    } else if let Some(ref reason) = net.last_reason {
        info!("network refresh note: {reason}");
    }
    log_live_sing_box_status(&snapshot.sing_box);
}

fn log_cached_cn_ip_meta(work_dir: &std::path::Path, ipv6: Ipv6Policy) {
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
    if ipv6 != Ipv6Policy::Passthrough {
        let v6_meta_path = cn_ipv6_meta_path(work_dir);
        if let Some(meta) = read_cn_ip_meta(&v6_meta_path) {
            info!(
                "cn_ipv6 meta: source_url={}, etag={}, last_modified={}, updated_at={}, cidr_count={}, content_hash={}",
                meta.source_url,
                meta.validators.etag.as_deref().unwrap_or("none"),
                meta.validators.last_modified.as_deref().unwrap_or("none"),
                meta.updated_at,
                meta.cidr_count,
                meta.content_hash
            );
        }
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

use crate::config::has_sniff_rule;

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

    #[test]
    fn test_format_live_recovery_line_idle_startup_delay_and_backoff_retry() {
        let mut snap = snapshot_for_lifecycle(GatewayLifecycleState::Running, None);
        assert_eq!(
            format_live_recovery_line(&snap),
            "gateway recovery: mode=idle, startup_delay_secs=0, in_flight=false, consecutive_failures=0, last_attempt=none, next_attempt=none, last_trigger=none"
        );

        snap.recovery.mode = crate::control::RecoveryMode::StartupDelay;
        snap.recovery.startup_delay_secs = 30;
        snap.recovery.next_attempt_at = Some("2026-12-29T12:00:30Z".to_string());
        snap.recovery.last_trigger = Some(RecoveryTrigger::StartupDelay);
        assert_eq!(
            format_live_recovery_line(&snap),
            "gateway recovery: mode=startup_delay, startup_delay_secs=30, in_flight=false, consecutive_failures=0, last_attempt=none, next_attempt=2026-12-29T12:00:30Z, last_trigger=startup_delay"
        );

        snap.recovery.mode = crate::control::RecoveryMode::BackoffRetry;
        snap.recovery.in_flight = true;
        snap.recovery.consecutive_failures = 3;
        snap.recovery.last_attempt_at = Some("2026-12-29T12:01:00Z".to_string());
        snap.recovery.next_attempt_at = Some("2026-12-29T12:01:30Z".to_string());
        snap.recovery.last_trigger = Some(RecoveryTrigger::ChildExit);
        assert_eq!(
            format_live_recovery_line(&snap),
            "gateway recovery: mode=backoff_retry, startup_delay_secs=30, in_flight=true, consecutive_failures=3, last_attempt=2026-12-29T12:01:00Z, next_attempt=2026-12-29T12:01:30Z, last_trigger=child_exit"
        );
    }
}
