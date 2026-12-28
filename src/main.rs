use clap::Parser;
use std::fs;
use std::time::Duration;
use tracing::{Level, error, info, warn};
use tracing_subscriber::FmtSubscriber;

use canto::cli::{
    Cli, Commands, ConfigCommands, RefreshArgs, RefreshTarget, RunArgs, handle_singbox,
    log_live_sing_box_status, log_offline_sing_box_status,
};
use canto::config::{
    HttpFetcher, PortsFilter, RefreshStatus, RuntimeConfigEngine, RuntimeNetworkHints, Settings,
    StartupLoadSource, extract_runtime_network_hints, has_sniff_rule, read_source_cache_meta,
    source_cache_meta_path,
};
use canto::control::{
    BoundControlSocket, ControlClient, GatewayControlHandle, GatewayStatusSnapshot,
    InitialCnIpStatusConfig, InitialSingBoxStatusConfig, InitialStatusConfig, RefreshTrigger,
    control_socket_path, execute_cn_ip_refresh, execute_cn_ip_sighup_reload,
    execute_source_refresh, spawn_sing_box_update_staging,
};
use canto::error::{CantoError, Result};
use canto::network::{
    CN_IP_CANDIDATE_TIMEOUT, NetworkGuard, check_bridge_nf_tproxy_warning,
    check_fw4_syn_flood_warning, cn_ip_meta_path, cn_ip_path, read_cn_ip_file, read_cn_ip_meta,
    resolve_cn_ip_urls, resolve_dns_bypass_gids, resolve_lan_cidrs, resolve_lan_ipv6_cidrs,
    update_cn_ip,
};
use canto::singbox::{
    GitHubReleaseClient, bootstrap_if_missing, probe_version_label, resolve_binary_paths,
};
use canto::supervisor::{BinarySwitchPlan, ProcessSupervisor, SupervisorTick, TickAction};

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    init_tracing(cli.verbose);

    if let Err(e) = run_app(cli).await {
        error!("{e}");
        std::process::exit(1);
    }
}

fn init_tracing(verbose: u8) {
    let level = match verbose {
        0 => Level::INFO,
        1 => Level::DEBUG,
        _ => Level::TRACE,
    };

    let subscriber = FmtSubscriber::builder()
        .with_max_level(level)
        .with_target(false)
        .with_thread_ids(false)
        .with_writer(std::io::stderr)
        .finish();

    let _ = tracing::subscriber::set_global_default(subscriber);
}

async fn run_app(cli: Cli) -> Result<()> {
    let settings = Settings::load(cli.config.as_deref())?;

    match cli.command {
        Commands::Run(args) => handle_run(args, settings).await,
        Commands::Status => handle_status(settings).await,
        Commands::Refresh(args) => handle_refresh(args, settings).await,
        Commands::Config(cmd) => handle_config(cmd, settings).await,
        Commands::Singbox(cmd) => handle_singbox(cmd, settings).await,
        Commands::CleanNetwork => handle_clean_network(settings),
    }
}

async fn handle_run(args: RunArgs, settings: Settings) -> Result<()> {
    info!("Starting canto orchestrator");

    fs::create_dir_all(&settings.canto.work_dir)?;

    // Server-only mode: network capture disabled and Web Studio enabled.
    // Operates purely as a configuration generator and web distribution service,
    // requiring no root privileges, sing-box process supervisor, or control socket.
    if !settings.network.enabled && settings.web.enabled {
        info!("canto running in server-only mode (Web Studio)");
        if settings.web.admin_token.trim().is_empty() {
            warn!(
                "Web Studio admin_token is empty; set [web].admin_token or CANTO_ADMIN_TOKEN to allow login"
            );
        }
        let web_server =
            canto::web::WebServer::new(settings.web.clone(), settings.canto.work_dir.clone());
        web_server.run().await?;
        info!("canto shutdown complete");
        return Ok(());
    }

    // Exclusively claim canto.sock before touching config.json or nftables so a
    // concurrent second instance never races past startup checks and tears down
    // the live instance's rules on exit.
    let socket_path = control_socket_path(&settings.canto.work_dir);
    let bound_control = BoundControlSocket::bind(socket_path).await?;

    let apply_network = settings.network.should_apply_capture(args.no_network)?;
    settings.singbox.update.validate()?;
    let cnip_fetcher = HttpFetcher::default().with_timeout(CN_IP_CANDIDATE_TIMEOUT);
    let binary_paths = resolve_binary_paths(&settings.singbox.binary, &settings.canto.work_dir);

    if settings.singbox.update.auto_download {
        let gh_client = GitHubReleaseClient::new(settings.singbox.update.api_base_url.as_deref())?;
        if let Some(boot) = bootstrap_if_missing(
            &binary_paths,
            &settings.singbox.update,
            &settings.canto.work_dir,
            &gh_client,
        )
        .await?
        {
            info!(
                "Bootstrapped sing-box binary {} at {}",
                boot.current_version,
                boot.binary_path.display()
            );
        }
    }

    let supervisor = ProcessSupervisor::new(
        settings.singbox.binary.clone(),
        settings.singbox.config_path.clone(),
        settings.canto.work_dir.clone(),
    );
    let initial_probe = supervisor.verify_binary()?;
    let initial_installed_version = Some(probe_version_label(&initial_probe));

    let config_engine = RuntimeConfigEngine::from_settings(&settings)?;
    let initial_report = config_engine.prepare_initial_detailed().await?;
    let initial_hints = extract_runtime_network_hints(&initial_report.overlayed);

    let mut network_guard = if apply_network {
        Some(
            NetworkGuard::start(
                settings.network.clone(),
                &settings.canto.work_dir,
                initial_hints,
                &cnip_fetcher,
            )
            .await?,
        )
    } else {
        info!("Network rules disabled (pure proxy mode)");
        None
    };

    // Bind Web Studio before spawning the control server task so any port bind
    // failure unwinds `bound_control` synchronously and removes canto.sock.
    let bound_web = if settings.web.enabled {
        let web_server =
            canto::web::WebServer::new(settings.web.clone(), settings.canto.work_dir.clone());
        Some(web_server.bind().await?)
    } else {
        None
    };

    let source_interval = (config_engine.is_url_source()
        && settings.singbox.refresh_interval_secs > 0)
        .then(|| Duration::from_secs(settings.singbox.refresh_interval_secs));
    let cnip_enabled = apply_network && settings.network.bypass_cn;
    let cnip_interval = (cnip_enabled && settings.network.cn_ip_refresh_interval_secs > 0)
        .then(|| Duration::from_secs(settings.network.cn_ip_refresh_interval_secs));
    let resolved_cn_ip_urls = if cnip_enabled {
        resolve_cn_ip_urls(&settings.network.cn_ip_urls)?
    } else {
        settings.network.cn_ip_urls.clone()
    };
    let cn_ip_initial = if cnip_enabled {
        let loaded = network_guard.as_ref().and_then(NetworkGuard::initial_cnip);
        InitialCnIpStatusConfig {
            enabled: true,
            disabled_reason: None,
            configured_sources: resolved_cn_ip_urls.clone(),
            active_source_url: loaded.and_then(|l| l.active_source_url.clone()),
            cidr_count: loaded.map(|l| l.cidrs.len()).unwrap_or(0),
            updated_at_unix: loaded.and_then(|l| l.updated_at_unix),
            downloaded_on_startup: loaded.is_some_and(|l| l.downloaded_on_startup),
            startup_note: loaded.and_then(|l| l.startup_note.clone()),
            interval: cnip_interval,
        }
    } else {
        let reason = if !apply_network {
            if args.no_network {
                "network capture disabled (--no-network)"
            } else {
                "network.enabled is false"
            }
        } else {
            "network.bypass_cn is false"
        };
        InitialCnIpStatusConfig::disabled(resolved_cn_ip_urls.clone(), reason)
    };

    let sing_box_initial = InitialSingBoxStatusConfig::from_local(
        &binary_paths,
        &settings.singbox.update,
        &settings.canto.work_dir,
        initial_installed_version,
    );
    let (control_handle, cmd_rx) = GatewayControlHandle::new(InitialStatusConfig {
        locator: config_engine.locator().clone(),
        startup_source: initial_report.load_source,
        startup_fallback_error: initial_report.fallback_error,
        source_interval,
        cn_ip: cn_ip_initial,
        sing_box: sing_box_initial,
    });

    if let Some(interval) = source_interval {
        if initial_report.load_source == StartupLoadSource::CacheFallback {
            let next_at = control_handle
                .snapshot()
                .source
                .next_refresh_at
                .unwrap_or_default();
            warn!("Started from source-cache.json fallback; scheduling backoff retry at {next_at}");
        } else {
            info!("Refreshing URL source every {} seconds", interval.as_secs());
        }
    }
    if let Some(interval) = cnip_interval {
        let next_at = control_handle
            .snapshot()
            .cn_ip
            .next_refresh_at
            .unwrap_or_default();
        info!(
            "Refreshing cn_ip.txt every {} seconds (next scheduled at {next_at})",
            interval.as_secs()
        );
    }

    let control_server = bound_control.into_server(control_handle.clone());
    let (control_shutdown_tx, control_shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let mut control_task = tokio::spawn(async move {
        control_server
            .run_with_signal(async {
                let _ = control_shutdown_rx.await;
            })
            .await
    });

    let (web_shutdown_tx, web_shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let web_task = bound_web.map(|bound_server| {
        tokio::spawn(async move {
            bound_server
                .run_with_signal(async {
                    let _ = web_shutdown_rx.await;
                })
                .await
        })
    });

    let (staging_shutdown_tx, staging_shutdown_rx) = tokio::sync::watch::channel(false);
    let mut active_staging_task: Option<tokio::task::JoinHandle<()>> = None;
    let supervisor_fut = async {
        supervisor
            .run_supervised_with_control(
                || control_handle.next_source_deadline(),
                || control_handle.next_cn_ip_deadline(),
                Some(cmd_rx),
                |pid| control_handle.set_sing_box_pid(pid),
                async |tick| match tick {
                    SupervisorTick::SourceRefresh => {
                        let Some(guard) = control_handle.begin_auto_refresh() else {
                            return TickAction::Continue;
                        };
                        match execute_source_refresh(
                            RefreshTrigger::Periodic,
                            false,
                            guard,
                            &config_engine,
                            &control_handle,
                            |next_hints| {
                                if let Some(net_guard) = network_guard.as_mut() {
                                    net_guard.refresh_hints(next_hints)?;
                                }
                                Ok(())
                            },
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
                            &config_engine,
                            &control_handle,
                            |next_hints| {
                                if let Some(net_guard) = network_guard.as_mut() {
                                    net_guard.refresh_hints(next_hints)?;
                                }
                                Ok(())
                            },
                        )
                        .await
                        {
                            Some(reply) => TickAction::RestartSingBox(Some(reply)),
                            None => TickAction::Continue,
                        }
                    }
                    SupervisorTick::CnIpRefresh | SupervisorTick::ManualCnIpRefresh { .. } => {
                        let (trigger, force, guard) = match tick {
                            SupervisorTick::CnIpRefresh => {
                                let Some(guard) = control_handle.begin_auto_cn_ip_refresh() else {
                                    return TickAction::Continue;
                                };
                                (RefreshTrigger::Periodic, false, guard)
                            }
                            SupervisorTick::ManualCnIpRefresh { force, guard } => {
                                (RefreshTrigger::Manual, force, guard)
                            }
                            _ => unreachable!(),
                        };
                        let current_cidrs = network_guard
                            .as_ref()
                            .map(|g| g.current_cnip().to_vec())
                            .unwrap_or_default();
                        execute_cn_ip_refresh(
                            trigger,
                            force,
                            guard,
                            &settings.canto.work_dir,
                            &resolved_cn_ip_urls,
                            &current_cidrs,
                            &cnip_fetcher,
                            &control_handle,
                            |next| {
                                if let Some(net_guard) = network_guard.as_mut() {
                                    net_guard.refresh_cnip(next.to_vec())?;
                                }
                                Ok(())
                            },
                        )
                        .await;
                        TickAction::Continue
                    }
                    SupervisorTick::CnIpFileReload => {
                        if cnip_enabled && let Some(net_guard) = network_guard.as_mut() {
                            execute_cn_ip_sighup_reload(
                                &settings.canto.work_dir,
                                &control_handle,
                                |next| net_guard.refresh_cnip(next),
                            );
                        }
                        TickAction::Continue
                    }
                    SupervisorTick::ManualSingBoxUpdate {
                        version,
                        force,
                        guard,
                    } => {
                        let client = match GitHubReleaseClient::new(
                            settings.singbox.update.api_base_url.as_deref(),
                        ) {
                            Ok(c) => c,
                            Err(e) => {
                                guard.complete(Err(e));
                                return TickAction::Continue;
                            }
                        };
                        active_staging_task = Some(spawn_sing_box_update_staging(
                            binary_paths.clone(),
                            settings.singbox.update.clone(),
                            settings.singbox.config_path.clone(),
                            version,
                            force,
                            client,
                            control_handle.clone(),
                            guard,
                            staging_shutdown_rx.clone(),
                        ));
                        TickAction::Continue
                    }
                    SupervisorTick::ApplyStagedSingBox(switch) => {
                        TickAction::SwitchSingBoxBinary(Box::new(BinarySwitchPlan::for_update(
                            *switch,
                            binary_paths.clone(),
                            settings.canto.work_dir.clone(),
                            settings.singbox.config_path.clone(),
                            settings.singbox.update.keep_backup,
                            control_handle.clone(),
                        )))
                    }
                    SupervisorTick::ManualSingBoxRollback { guard } => {
                        TickAction::SwitchSingBoxBinary(Box::new(BinarySwitchPlan::for_rollback(
                            guard,
                            binary_paths.clone(),
                            settings.canto.work_dir.clone(),
                            settings.singbox.config_path.clone(),
                            settings.singbox.update.keep_backup,
                            control_handle.clone(),
                        )))
                    }
                },
            )
            .await
    };

    let run_res = if let Some(mut task) = web_task {
        tokio::select! {
            res = supervisor_fut => {
                let _ = web_shutdown_tx.send(());
                match (&mut task).await {
                    Ok(Err(e)) => error!("Web Studio server error on exit: {e}"),
                    Err(e) => warn!("Web Studio task join error: {e}"),
                    Ok(Ok(())) => {}
                }
                res
            }
            web_join_res = &mut task => {
                match web_join_res {
                    Ok(Err(e)) => Err(e),
                    Err(e) => Err(CantoError::Web(format!("Web Studio task panicked: {e}"))),
                    Ok(Ok(())) => Err(CantoError::Web("Web Studio server exited unexpectedly".to_string())),
                }
            }
        }
    } else {
        supervisor_fut.await
    };

    let _ = staging_shutdown_tx.send(true);
    if let Some(mut staging_task) = active_staging_task
        && tokio::time::timeout(Duration::from_secs(5), &mut staging_task)
            .await
            .is_err()
    {
        staging_task.abort();
        let _ = staging_task.await;
    }

    let _ = control_shutdown_tx.send(());
    match (&mut control_task).await {
        Ok(Err(e)) => warn!("Gateway control socket error on exit: {e}"),
        Err(e) => warn!("Gateway control socket join error: {e}"),
        Ok(Ok(())) => {}
    }

    run_res?;
    info!("canto shutdown complete");
    Ok(())
}

async fn handle_refresh(args: RefreshArgs, settings: Settings) -> Result<()> {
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
    }
}

async fn handle_status(settings: Settings) -> Result<()> {
    info!("Checking canto environment status...");

    let client = ControlClient::new(control_socket_path(&settings.canto.work_dir));
    let mut live_status_shown = false;
    match client.status_if_running().await {
        Ok(Some(snapshot)) => {
            log_live_gateway_status(&snapshot);
            live_status_shown = true;
            if let Some(config) = read_runtime_json(&settings.singbox.config_path)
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
            probe_offline_source(&settings).await;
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
        settings.singbox.binary.clone(),
        settings.singbox.config_path.clone(),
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
        log_offline_sing_box_status(&settings);
    }

    if settings.web.enabled {
        info!(
            "web studio: Enabled (http://{}, token={})",
            settings.web.listen,
            if settings.web.admin_token.is_empty() {
                "none"
            } else {
                "configured"
            }
        );
        info!(
            "web studio public url: {}",
            settings.web.resolve_public_url()
        );
    } else {
        info!("web studio: Disabled");
    }

    if settings.singbox.config_path.exists() {
        info!(
            "runtime config: Found ({})",
            settings.singbox.config_path.display()
        );
        if let Some(hints) = read_runtime_hints(&settings.singbox.config_path) {
            info!("fakeip_ipv4: {:?}", hints.fakeip_ipv4);
            info!("clash_api_port: {:?}", hints.clash_api_port);
        }
        let _ = supervisor.check_config(None);
    } else {
        info!(
            "runtime config: Not generated yet ({})",
            settings.singbox.config_path.display()
        );
    }

    info!(
        "hosts overlay: enabled={}, paths={:?}",
        settings.singbox.hosts_enabled, settings.singbox.hosts_paths
    );
    info!(
        "clash_api_listen override: {}",
        settings
            .singbox
            .clash_api_listen
            .as_deref()
            .unwrap_or("none")
    );
    info!("capture: tproxy");
    info!("bypass_cn: {}", settings.network.bypass_cn);
    info!(
        "cn_ip_refresh_interval_secs: {}",
        settings.network.cn_ip_refresh_interval_secs
    );
    if settings.network.cn_ip_urls.is_empty() {
        info!("cn_ip_urls: built-in defaults");
    } else {
        info!("cn_ip_urls: {:?}", settings.network.cn_ip_urls);
    }
    info!("rule_priority: {}", settings.network.rule_priority);
    info!("tproxy fwmark: {:#x}", settings.network.fwmark);
    info!(
        "sing-box routing mark: {:#x}",
        settings.network.routing_mark
    );
    info!("bypass_marks: {:?}", settings.network.bypass_marks);
    info!(
        "proxy scope: lan={}, local={}, docker={}, docker_cidrs={:?}",
        settings.network.lan,
        settings.network.local,
        settings.network.docker,
        settings.network.docker_cidrs
    );
    let ports_str = match &settings.network.ports {
        PortsFilter::Common => "common".to_string(),
        PortsFilter::All => "all".to_string(),
        PortsFilter::Custom(ports) => format!("{ports:?}"),
    };
    info!(
        "proxy traffic: tcp={}, udp={}, ports={}",
        settings.network.tcp, settings.network.udp, ports_str
    );
    match resolve_lan_cidrs(&settings.network.lan_cidrs) {
        Ok(cidrs) => info!("LAN CIDRs: {}", cidrs.join(", ")),
        Err(e) => error!("LAN CIDRs: {e}"),
    }
    match resolve_lan_ipv6_cidrs(&settings.network.lan_ipv6_cidrs) {
        Ok(cidrs) => info!("LAN IPv6 CIDRs: {}", cidrs.join(", ")),
        Err(e) => error!("LAN IPv6 CIDRs: {e}"),
    }
    info!(
        "dns_bypass_gids: {:?}",
        resolve_dns_bypass_gids(&settings.network.dns_bypass_gids)
    );
    if let Some(warning) = check_fw4_syn_flood_warning(settings.network.fwmark) {
        warn!("{warning}");
    }
    if let Some(warning) =
        check_bridge_nf_tproxy_warning(settings.network.lan, settings.network.docker)
    {
        warn!("{warning}");
    }
    if settings.network.bypass_cn {
        let path = cn_ip_path(&settings.canto.work_dir);
        match read_cn_ip_file(&settings.canto.work_dir) {
            Ok(Some(cidrs)) => info!("cn_ip.txt: {} IPv4 CIDRs ({})", cidrs.len(), path.display()),
            Ok(None) => info!(
                "cn_ip.txt: missing ({}); will download on run",
                path.display()
            ),
            Err(e) => error!("cn_ip.txt: {e}"),
        }
    }
    Ok(())
}

fn log_live_gateway_status(snapshot: &GatewayStatusSnapshot) {
    info!(
        "gateway: Running (pid={}, started_at={})",
        snapshot.gateway_pid, snapshot.started_at
    );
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

async fn probe_offline_source(settings: &Settings) {
    match RuntimeConfigEngine::from_settings(settings) {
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

async fn handle_config(cmd: ConfigCommands, settings: Settings) -> Result<()> {
    match cmd {
        ConfigCommands::Generate { output } => {
            let engine = RuntimeConfigEngine::from_settings(&settings)?;
            let path = engine.export_overlay(output.as_deref()).await?;
            info!("Generated runtime configuration at: {}", path.display());
            Ok(())
        }
        ConfigCommands::Check { config } => {
            let supervisor = ProcessSupervisor::new(
                settings.singbox.binary.clone(),
                settings.singbox.config_path.clone(),
                settings.canto.work_dir.clone(),
            );
            if let Some(target) = config.as_deref() {
                supervisor.check_config(Some(target))
            } else {
                let engine = RuntimeConfigEngine::from_settings(&settings)?;
                engine.export_overlay(None).await?;
                supervisor.check_config(None)
            }
        }
        ConfigCommands::Init { path } => {
            let toml_str = settings.to_toml_string()?;
            fs::write(&path, toml_str)?;
            info!(
                "Generated default configuration file at: {}",
                path.display()
            );
            Ok(())
        }
        ConfigCommands::DumpNft => {
            let hints = read_runtime_hints(&settings.singbox.config_path).unwrap_or_else(|| {
                info!("runtime config not found or unreadable; dump omits runtime hints");
                RuntimeNetworkHints::default()
            });
            let ruleset =
                NetworkGuard::dump_ruleset(&settings.network, &settings.canto.work_dir, &hints)?;
            print!("{ruleset}");
            Ok(())
        }
        ConfigCommands::UpdateCnIp { force } => {
            let report = update_cn_ip(
                &settings.canto.work_dir,
                &settings.network.cn_ip_urls,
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

fn read_runtime_json(path: &std::path::Path) -> Option<serde_json::Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn read_runtime_hints(path: &std::path::Path) -> Option<RuntimeNetworkHints> {
    let value = read_runtime_json(path)?;
    Some(extract_runtime_network_hints(&value))
}

fn handle_clean_network(settings: Settings) -> Result<()> {
    NetworkGuard::teardown_manual(&settings.network)
}
