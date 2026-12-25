use clap::Parser;
use std::fs;
use std::time::Duration;
use tracing::{Level, error, info, warn};
use tracing_subscriber::FmtSubscriber;

use canto::cli::{Cli, Commands, ConfigCommands, RunArgs};
use canto::config::{
    HttpFetcher, PortsFilter, RuntimeConfigEngine, RuntimeNetworkHints, Settings,
    extract_runtime_network_hints, has_sniff_rule,
};
use canto::error::{CantoError, Result};
use canto::network::{
    NetworkGuard, check_bridge_nf_tproxy_warning, check_fw4_syn_flood_warning, cn_ip_path,
    fetch_cn_ip, read_cn_ip_file, resolve_dns_bypass_gids, resolve_lan_cidrs,
    resolve_lan_ipv6_cidrs, update_cn_ip, write_cn_ip_file,
};
use canto::supervisor::{ProcessSupervisor, SupervisorTick, TickAction};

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
        Commands::Config(cmd) => handle_config(cmd, settings).await,
        Commands::CleanNetwork => handle_clean_network(settings),
    }
}

async fn handle_run(args: RunArgs, settings: Settings) -> Result<()> {
    info!("Starting canto orchestrator");

    fs::create_dir_all(&settings.canto.work_dir)?;

    // Server-only mode: network capture disabled and Web Studio enabled.
    // Operates purely as a configuration generator and web distribution service,
    // requiring no root privileges or sing-box process supervisor.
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

    let apply_network = settings.network.should_apply_capture(args.no_network)?;
    let fetcher = HttpFetcher::default();

    let supervisor = ProcessSupervisor::new(
        settings.singbox.binary.clone(),
        settings.singbox.config_path.clone(),
        settings.canto.work_dir.clone(),
    );
    supervisor.verify_binary()?;

    let config_engine = RuntimeConfigEngine::from_settings(&settings)?;
    let initial_overlayed = config_engine.prepare_initial().await?;
    let initial_hints = extract_runtime_network_hints(&initial_overlayed);

    let mut network_guard = if apply_network {
        Some(
            NetworkGuard::start(
                settings.network.clone(),
                &settings.canto.work_dir,
                initial_hints,
                &fetcher,
            )
            .await?,
        )
    } else {
        info!("Network rules disabled (pure proxy mode)");
        None
    };

    let (web_shutdown_tx, web_shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let web_task = if settings.web.enabled {
        let web_server =
            canto::web::WebServer::new(settings.web.clone(), settings.canto.work_dir.clone());
        let bound_server = web_server.bind().await?;
        Some(tokio::spawn(async move {
            bound_server
                .run_with_signal(async {
                    let _ = web_shutdown_rx.await;
                })
                .await
        }))
    } else {
        None
    };

    let source_interval = (config_engine.is_url_source()
        && settings.singbox.refresh_interval_secs > 0)
        .then(|| Duration::from_secs(settings.singbox.refresh_interval_secs));
    let cnip_interval = (apply_network
        && settings.network.bypass_cn
        && settings.network.cn_ip_refresh_interval_secs > 0)
        .then(|| Duration::from_secs(settings.network.cn_ip_refresh_interval_secs));

    if let Some(interval) = source_interval {
        info!("Refreshing URL source every {} seconds", interval.as_secs());
    }
    if let Some(interval) = cnip_interval {
        info!("Refreshing cn_ip.txt every {} seconds", interval.as_secs());
    }

    let supervisor_fut = async {
        supervisor
            .run_supervised_with_schedule(source_interval, cnip_interval, async |tick| {
                match tick {
                    SupervisorTick::SourceRefresh => {
                        match config_engine
                            .refresh_with(|next_hints| {
                                if let Some(guard) = network_guard.as_mut() {
                                    guard.refresh_hints(next_hints)?;
                                }
                                Ok(())
                            })
                            .await
                        {
                            Ok(canto::config::RefreshOutcome::Apply { .. }) => {
                                TickAction::RestartSingBox
                            }
                            Ok(canto::config::RefreshOutcome::KeepCurrent) => TickAction::Continue,
                            Err(e) => {
                                warn!("Refresh failed: {e}");
                                TickAction::Continue
                            }
                        }
                    }
                    SupervisorTick::CnIpRefresh => match fetch_cn_ip(&fetcher).await {
                        Ok((body, cidrs)) => {
                            if let Some(guard) = network_guard.as_mut()
                                && let Err(e) = guard.refresh_cnip(cidrs)
                            {
                                warn!(
                                    "Failed to refresh nftables after cn_ip fetch: {e}; keeping previous cn_ip.txt and rules"
                                );
                                return TickAction::Continue;
                            }
                            let path = cn_ip_path(&settings.canto.work_dir);
                            if let Err(e) = write_cn_ip_file(&path, &body) {
                                warn!("Failed to write refreshed cn_ip.txt: {e}");
                            }
                            TickAction::Continue
                        }
                        Err(e) => {
                            warn!("cn_ip.txt refresh failed: {e}; keeping current list");
                            TickAction::Continue
                        }
                    },
                    SupervisorTick::CnIpFileReload => {
                        if settings.network.bypass_cn
                            && let Some(guard) = network_guard.as_mut()
                        {
                            match read_cn_ip_file(&settings.canto.work_dir) {
                                Ok(Some(cidrs)) => {
                                    if let Err(e) = guard.refresh_cnip(cidrs) {
                                        warn!("Failed to refresh nftables from cn_ip.txt: {e}");
                                    }
                                }
                                Ok(None) => {
                                    warn!("SIGHUP received, but cn_ip.txt is missing or unusable; keeping current @cnip");
                                }
                                Err(e) => {
                                    warn!("Failed to read cn_ip.txt on SIGHUP: {e}");
                                }
                            }
                        }
                        TickAction::Continue
                    }
                }
            })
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

    run_res?;
    info!("canto shutdown complete");
    Ok(())
}

async fn handle_status(settings: Settings) -> Result<()> {
    info!("Checking canto environment status...");

    match RuntimeConfigEngine::from_settings(&settings) {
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

    let supervisor = ProcessSupervisor::new(
        settings.singbox.binary.clone(),
        settings.singbox.config_path.clone(),
        settings.canto.work_dir.clone(),
    );

    match supervisor.verify_binary() {
        Ok(_) => info!(
            "sing-box binary: Available ({})",
            settings.singbox.binary.display()
        ),
        Err(e) => error!("sing-box binary: Missing or unusable ({e})"),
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
        ConfigCommands::UpdateCnIp => {
            let cidrs = update_cn_ip(&settings.canto.work_dir, &HttpFetcher::default()).await?;
            info!(
                "Updated {} with {} CN IPv4 CIDRs; send SIGHUP to a running canto process (or restart the service) to refresh table inet canto immediately",
                cn_ip_path(&settings.canto.work_dir).display(),
                cidrs.len()
            );
            Ok(())
        }
    }
}

fn read_runtime_hints(path: &std::path::Path) -> Option<RuntimeNetworkHints> {
    let text = fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(extract_runtime_network_hints(&value))
}

fn handle_clean_network(settings: Settings) -> Result<()> {
    NetworkGuard::teardown_manual(&settings.network)
}
