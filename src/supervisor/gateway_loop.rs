use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tokio::process::Child;
use tokio::select;
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

use crate::config::{
    GatewayConfig, HttpFetcher, NetworkSettings, RuntimeConfigEngine, StartupLoadSource,
    extract_runtime_network_hints, load_gateway_config, save_gateway_config,
};
use crate::control::{
    ConfigChangeTier, GatewayActionResponse, GatewayCommand, GatewayControlHandle,
    GatewayLifecycleState, InitialLifecycleConfig, InitialSingBoxStatusConfig, InitialStatusConfig,
    LifecycleOpGuard, PendingRefreshReply, RefreshTrigger, execute_cn_ip_refresh,
    execute_cn_ip_sighup_reload, execute_source_refresh, spawn_sing_box_update_staging,
};
use crate::error::{CantoError, Result};
use crate::network::{CN_IP_CANDIDATE_TIMEOUT, NetworkGuard, resolve_cn_ip_urls};
use crate::singbox::{
    GitHubReleaseClient, SingBoxBinaryPaths, bootstrap_if_missing, probe_version_label,
    resolve_binary_paths,
};
use crate::supervisor::gateway_apply::{
    build_cn_ip_config, build_initial_status_parts, wait_health_window,
};
use crate::supervisor::process::{DEFAULT_HEALTH_WINDOW, ProcessSupervisor};
use crate::supervisor::switch::{BinarySwitchPlan, SwitchOutcome, execute_binary_switch};

/// Default health observation window for gateway start, restart, and Tier-2 config apply.
pub const DEFAULT_START_HEALTH_WINDOW: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct GatewayRuntimeOptions {
    pub work_dir: PathBuf,
    pub web_gateway_mode: bool,
    pub no_network: bool,
    pub web_port: Option<u16>,
    pub start_health_window: Duration,
    pub binary_switch_health_window: Duration,
}

impl GatewayRuntimeOptions {
    pub fn new(work_dir: PathBuf, web_gateway_mode: bool, no_network: bool) -> Self {
        Self {
            work_dir,
            web_gateway_mode,
            no_network,
            web_port: None,
            start_health_window: DEFAULT_START_HEALTH_WINDOW,
            binary_switch_health_window: DEFAULT_HEALTH_WINDOW,
        }
    }
}

pub(super) struct RunningState {
    pub(super) config: GatewayConfig,
    pub(super) supervisor: ProcessSupervisor,
    pub(super) binary_paths: SingBoxBinaryPaths,
    pub(super) config_engine: RuntimeConfigEngine,
    pub(super) network_guard: Option<NetworkGuard>,
    pub(super) apply_network: bool,
    pub(super) cnip_enabled: bool,
    pub(super) resolved_cn_ip_urls: Vec<String>,
    pub(super) child: Child,
    pub(super) pending_refresh_reply: Option<PendingRefreshReply>,
    pub(super) active_staging_task: Option<tokio::task::JoinHandle<()>>,
    pub(super) staging_shutdown_tx: watch::Sender<bool>,
    pub(super) staging_shutdown_rx: watch::Receiver<bool>,
}

pub(super) enum RuntimePhase {
    Standby,
    Running(Box<RunningState>),
    Shutdown(Result<()>),
}

/// Orchestrates the 4-state gateway lifecycle (`Uninitialized` / `Stopped` / `Running` / `Error`),
/// persistent start/stop, child-only restart, standby `sing-box` install, and tiered hot apply
/// with staging pre-check and rollback safety.
pub struct GatewayRuntime {
    pub(super) opts: GatewayRuntimeOptions,
    pub(super) handle: GatewayControlHandle,
    cmd_rx: mpsc::Receiver<GatewayCommand>,
    pub(super) cnip_fetcher: HttpFetcher,
    pub(super) active_config: Option<GatewayConfig>,
    initial_error: Option<String>,
}

impl GatewayRuntime {
    pub fn init(opts: GatewayRuntimeOptions) -> Result<(Self, GatewayControlHandle)> {
        fs::create_dir_all(&opts.work_dir)?;
        let cnip_fetcher = HttpFetcher::default().with_timeout(CN_IP_CANDIDATE_TIMEOUT);

        let (active_config, lifecycle, last_error) = match load_gateway_config(&opts.work_dir) {
            Ok(Some(cfg)) => {
                if !cfg.enabled {
                    if !opts.web_gateway_mode {
                        return Err(CantoError::Config(
                            "gateway.json has enabled=false; set enabled=true or enable [web].gateway"
                                .to_string(),
                        ));
                    }
                    let _ = NetworkGuard::teardown_manual(&cfg.network);
                }
                (Some(cfg), GatewayLifecycleState::Stopped, None)
            }
            Ok(None) => {
                if !opts.web_gateway_mode {
                    return Err(CantoError::Config(format!(
                        "Gateway config '{}' not found; create work_dir/gateway.json or enable [web].gateway = true",
                        crate::config::gateway_config_path(&opts.work_dir).display()
                    )));
                }
                let _ = NetworkGuard::teardown_manual(&NetworkSettings::default());
                (None, GatewayLifecycleState::Uninitialized, None)
            }
            Err(err) => {
                if !opts.web_gateway_mode {
                    return Err(err);
                }
                let _ = NetworkGuard::teardown_manual(&NetworkSettings::default());
                (None, GatewayLifecycleState::Error, Some(err.to_string()))
            }
        };

        let (locator, source_interval, cn_ip, sing_box, clash_api_ui_url) =
            build_initial_status_parts(&opts.work_dir, active_config.as_ref());

        let (handle, cmd_rx) = GatewayControlHandle::new_with_lifecycle(InitialLifecycleConfig {
            lifecycle,
            last_error: last_error.clone(),
            network_capture_active: false,
            clash_api_ui_url,
            status: InitialStatusConfig {
                locator,
                startup_source: StartupLoadSource::File,
                startup_fallback_error: None,
                source_interval,
                cn_ip,
                sing_box,
            },
        });

        Ok((
            Self {
                opts,
                handle: handle.clone(),
                cmd_rx,
                cnip_fetcher,
                active_config,
                initial_error: last_error,
            },
            handle,
        ))
    }

    pub async fn run(mut self) -> Result<()> {
        #[cfg(unix)]
        let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .map_err(|e| CantoError::Process(format!("Failed to listen for SIGTERM: {e}")))?;
        #[cfg(unix)]
        let mut sighup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
            .map_err(|e| CantoError::Process(format!("Failed to listen for SIGHUP: {e}")))?;

        let mut phase = if let Some(cfg) = self.active_config.clone()
            && cfg.enabled
        {
            match self.start_from_config(cfg).await {
                Ok(running) => RuntimePhase::Running(Box::new(running)),
                Err(err) => {
                    if !self.opts.web_gateway_mode {
                        return Err(err);
                    }
                    warn!("Gateway failed to start on boot; staying online in Error state: {err}");
                    self.enter_error_state(err.to_string());
                    RuntimePhase::Standby
                }
            }
        } else {
            if let Some(ref err) = self.initial_error {
                warn!("Gateway entered Error standby on boot: {err}");
            }
            RuntimePhase::Standby
        };

        loop {
            phase = match phase {
                RuntimePhase::Standby => {
                    self.step_standby(
                        #[cfg(unix)]
                        &mut sigterm,
                    )
                    .await
                }
                RuntimePhase::Running(running) => {
                    self.step_running(
                        *running,
                        #[cfg(unix)]
                        &mut sigterm,
                        #[cfg(unix)]
                        &mut sighup,
                    )
                    .await
                }
                RuntimePhase::Shutdown(res) => return res,
            };
        }
    }

    pub(super) fn enter_error_state(&self, reason: String) {
        let net = self
            .active_config
            .as_ref()
            .map(|c| c.network.clone())
            .unwrap_or_default();
        let _ = NetworkGuard::teardown_manual(&net);
        self.handle.set_sing_box_pid(None);
        self.handle
            .set_lifecycle_state(GatewayLifecycleState::Error, Some(reason), false);
    }

    pub(super) fn action_response(
        &self,
        message: String,
        restarted_sing_box: bool,
        updated_nft: bool,
        config_tier: Option<ConfigChangeTier>,
    ) -> GatewayActionResponse {
        let snap = self.handle.snapshot();
        GatewayActionResponse {
            lifecycle: snap.lifecycle,
            message,
            sing_box_pid: snap.sing_box_pid,
            network_capture_active: snap.network_capture_active,
            restarted_sing_box,
            updated_nft,
            config_tier,
        }
    }

    async fn step_standby(
        &mut self,
        #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
    ) -> RuntimePhase {
        let cmd = {
            #[cfg(unix)]
            {
                select! {
                    _ = tokio::signal::ctrl_c() => return RuntimePhase::Shutdown(Ok(())),
                    _ = sigterm.recv() => return RuntimePhase::Shutdown(Ok(())),
                    cmd = self.cmd_rx.recv() => cmd,
                }
            }
            #[cfg(not(unix))]
            {
                select! {
                    _ = tokio::signal::ctrl_c() => return RuntimePhase::Shutdown(Ok(())),
                    cmd = self.cmd_rx.recv() => cmd,
                }
            }
        };

        let Some(cmd) = cmd else {
            return RuntimePhase::Shutdown(Ok(()));
        };

        match cmd {
            GatewayCommand::StartGateway { guard } => self.handle_start_gateway(guard).await,
            GatewayCommand::StopGateway { guard } => {
                if let Some(mut cfg) = self.active_config.clone() {
                    cfg.enabled = false;
                    if let Err(err) = save_gateway_config(&self.opts.work_dir, &cfg) {
                        guard.complete(Err(err));
                        return RuntimePhase::Standby;
                    }
                    self.publish_standby_observability(Some(&cfg));
                    self.active_config = Some(cfg);
                    self.handle
                        .set_lifecycle_state(GatewayLifecycleState::Stopped, None, false);
                }
                guard.complete(Ok(self.action_response(
                    "Gateway is already stopped".to_string(),
                    false,
                    false,
                    None,
                )));
                RuntimePhase::Standby
            }
            GatewayCommand::RestartSingBox { guard } => {
                guard.complete(Err(CantoError::Conflict(
                    "gateway is not running; start the gateway first".to_string(),
                )));
                RuntimePhase::Standby
            }
            GatewayCommand::ApplyGatewayConfig { config, guard } => {
                self.handle_apply_config_standby(*config, guard).await;
                RuntimePhase::Standby
            }
            GatewayCommand::InstallStandbySingBox {
                version,
                force,
                overrides,
                guard,
            } => {
                self.handle_install_standby(version, force, overrides, guard)
                    .await;
                RuntimePhase::Standby
            }
            GatewayCommand::RefreshSource { guard, .. } => {
                guard.complete(Err(CantoError::Conflict(
                    "gateway is not running".to_string(),
                )));
                RuntimePhase::Standby
            }
            GatewayCommand::RefreshCnIp { guard, .. } => {
                guard.complete(Err(CantoError::Conflict(
                    "gateway is not running".to_string(),
                )));
                RuntimePhase::Standby
            }
            GatewayCommand::UpdateSingBox { guard, .. }
            | GatewayCommand::RollbackSingBox { guard } => {
                guard.complete(Err(CantoError::Conflict(
                    "gateway is not running; use standby install instead".to_string(),
                )));
                RuntimePhase::Standby
            }
            GatewayCommand::ApplyStagedSingBox(switch) => {
                switch.guard.complete(Err(CantoError::Conflict(
                    "gateway is not running".to_string(),
                )));
                RuntimePhase::Standby
            }
        }
    }

    async fn handle_start_gateway(&mut self, guard: LifecycleOpGuard) -> RuntimePhase {
        let cfg = match load_gateway_config(&self.opts.work_dir) {
            Ok(Some(c)) => c,
            Ok(None) => {
                guard.complete(Err(CantoError::Config(
                    "gateway.json not found; save gateway configuration before starting"
                        .to_string(),
                )));
                return RuntimePhase::Standby;
            }
            Err(err) => {
                self.enter_error_state(err.to_string());
                guard.complete(Err(err));
                return RuntimePhase::Standby;
            }
        };

        match self.start_from_config(cfg.clone()).await {
            Ok(mut running) => {
                running.config.enabled = true;
                if let Err(err) = save_gateway_config(&self.opts.work_dir, &running.config) {
                    ProcessSupervisor::terminate_child(&mut running.child).await;
                    drop(running.network_guard);
                    self.enter_error_state(err.to_string());
                    guard.complete(Err(err));
                    return RuntimePhase::Standby;
                }
                self.active_config = Some(running.config.clone());
                let pid = running.child.id();
                guard.complete(Ok(GatewayActionResponse {
                    lifecycle: GatewayLifecycleState::Running,
                    message: "Gateway started".to_string(),
                    sing_box_pid: pid,
                    network_capture_active: running.apply_network,
                    restarted_sing_box: true,
                    updated_nft: running.apply_network,
                    config_tier: None,
                }));
                RuntimePhase::Running(Box::new(running))
            }
            Err(err) => {
                self.active_config = Some(cfg);
                self.enter_error_state(err.to_string());
                guard.complete(Err(err));
                RuntimePhase::Standby
            }
        }
    }

    async fn start_from_config(&self, config: GatewayConfig) -> Result<RunningState> {
        config.validate_for_start()?;
        let apply_network = config.network.should_apply_capture(self.opts.no_network)?;
        let binary_paths = resolve_binary_paths(&config.singbox.binary, &self.opts.work_dir);

        if config.singbox.update.auto_download {
            let gh_client =
                GitHubReleaseClient::new(config.singbox.update.api_base_url.as_deref())?;
            let update_cfg = config.singbox.update.clone();
            if let Some(boot) =
                bootstrap_if_missing(&binary_paths, &update_cfg, &self.opts.work_dir, &gh_client)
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
            config.singbox.binary.clone(),
            config.singbox.config_path.clone(),
            self.opts.work_dir.clone(),
        )
        .with_health_window(self.opts.binary_switch_health_window)
        .with_log_buffer(self.handle.log_buffer());
        let probe = supervisor.verify_binary()?;
        let installed_ver = Some(probe_version_label(&probe));

        let config_engine = RuntimeConfigEngine::from_gateway_config(&self.opts.work_dir, &config)?;
        let initial_report = config_engine.prepare_initial_detailed().await?;
        let initial_hints = extract_runtime_network_hints(&initial_report.overlayed);

        let network_guard = if apply_network {
            Some(
                NetworkGuard::start_with_web_port(
                    config.network.clone(),
                    &self.opts.work_dir,
                    initial_hints,
                    self.opts.web_port,
                    &self.cnip_fetcher,
                )
                .await?,
            )
        } else {
            info!("Network rules disabled (pure proxy mode)");
            None
        };

        let cnip_enabled = apply_network && config.network.bypass_cn;
        let resolved_cn_ip_urls = if cnip_enabled {
            resolve_cn_ip_urls(&config.network.cn_ip_urls)?
        } else {
            config.network.cn_ip_urls.clone()
        };
        let source_interval = (config_engine.is_url_source()
            && config.singbox.refresh_interval_secs > 0)
            .then(|| Duration::from_secs(config.singbox.refresh_interval_secs));
        let cnip_interval = (cnip_enabled && config.network.cn_ip_refresh_interval_secs > 0)
            .then(|| Duration::from_secs(config.network.cn_ip_refresh_interval_secs));
        let cn_ip_cfg = build_cn_ip_config(
            cnip_enabled,
            apply_network,
            self.opts.no_network,
            resolved_cn_ip_urls.clone(),
            network_guard.as_ref().and_then(NetworkGuard::initial_cnip),
            cnip_interval,
        );
        let sing_box_cfg = InitialSingBoxStatusConfig::from_local(
            &binary_paths,
            &config.singbox.update,
            &self.opts.work_dir,
            installed_ver,
        );

        let mut child = supervisor.spawn_child().await?;
        self.handle.reconfigure_source_observability(
            config_engine.locator(),
            source_interval,
            initial_report.load_source,
            initial_report.fallback_error,
            true,
        );
        self.handle.reconfigure_cn_ip_observability(cn_ip_cfg);
        self.handle.replace_sing_box_observability(sing_box_cfg);
        self.handle
            .set_clash_api_ui_url(config.clash_api_ui_url.clone());
        self.handle.set_sing_box_pid(child.id());
        self.handle
            .set_lifecycle_state(GatewayLifecycleState::Running, None, apply_network);

        if let Err(err) = wait_health_window(&mut child, self.opts.start_health_window).await {
            ProcessSupervisor::terminate_child(&mut child).await;
            drop(network_guard);
            self.publish_standby_observability(Some(&config));
            self.handle.set_sing_box_pid(None);
            self.handle.set_lifecycle_state(
                GatewayLifecycleState::Error,
                Some(err.to_string()),
                false,
            );
            return Err(err);
        }

        let (staging_shutdown_tx, staging_shutdown_rx) = watch::channel(false);
        Ok(RunningState {
            config,
            supervisor,
            binary_paths,
            config_engine,
            network_guard,
            apply_network,
            cnip_enabled,
            resolved_cn_ip_urls,
            child,
            pending_refresh_reply: None,
            active_staging_task: None,
            staging_shutdown_tx,
            staging_shutdown_rx,
        })
    }

    async fn step_running(
        &mut self,
        mut state: RunningState,
        #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
        #[cfg(unix)] sighup: &mut tokio::signal::unix::Signal,
    ) -> RuntimePhase {
        let source_deadline = self.handle.next_source_deadline();
        let cnip_deadline = self.handle.next_cn_ip_deadline();

        enum Event {
            ChildExited(std::io::Result<std::process::ExitStatus>),
            Shutdown,
            Sighup,
            Command(GatewayCommand),
            SourceDue,
            CnIpDue,
        }

        let event = {
            #[cfg(unix)]
            {
                select! {
                    status = state.child.wait() => Event::ChildExited(status),
                    _ = tokio::signal::ctrl_c() => Event::Shutdown,
                    _ = sigterm.recv() => Event::Shutdown,
                    _ = sighup.recv() => Event::Sighup,
                    cmd = recv_cmd_or_pending(&mut self.cmd_rx) => Event::Command(cmd),
                    _ = sleep_until_opt(source_deadline) => Event::SourceDue,
                    _ = sleep_until_opt(cnip_deadline) => Event::CnIpDue,
                }
            }
            #[cfg(not(unix))]
            {
                select! {
                    status = state.child.wait() => Event::ChildExited(status),
                    _ = tokio::signal::ctrl_c() => Event::Shutdown,
                    cmd = recv_cmd_or_pending(&mut self.cmd_rx) => Event::Command(cmd),
                    _ = sleep_until_opt(source_deadline) => Event::SourceDue,
                    _ = sleep_until_opt(cnip_deadline) => Event::CnIpDue,
                }
            }
        };

        match event {
            Event::Shutdown => {
                ProcessSupervisor::terminate_child(&mut state.child).await;
                cleanup_running_tasks(&mut state).await;
                self.handle.set_sing_box_pid(None);
                drop(state.network_guard);
                RuntimePhase::Shutdown(Ok(()))
            }
            Event::ChildExited(status) => {
                cleanup_running_tasks(&mut state).await;
                drop(state.network_guard);
                self.handle.set_sing_box_pid(None);
                match ProcessSupervisor::map_exit_status(status) {
                    Ok(()) if !self.opts.web_gateway_mode => RuntimePhase::Shutdown(Ok(())),
                    Ok(()) => {
                        self.handle.set_lifecycle_state(
                            GatewayLifecycleState::Stopped,
                            None,
                            false,
                        );
                        RuntimePhase::Standby
                    }
                    Err(err) if !self.opts.web_gateway_mode => RuntimePhase::Shutdown(Err(err)),
                    Err(err) => {
                        self.enter_error_state(err.to_string());
                        RuntimePhase::Standby
                    }
                }
            }
            Event::Sighup => {
                if state.cnip_enabled
                    && let Some(ref mut net_guard) = state.network_guard
                {
                    execute_cn_ip_sighup_reload(&self.opts.work_dir, &self.handle, |next| {
                        net_guard.refresh_cnip(next)
                    });
                }
                RuntimePhase::Running(Box::new(state))
            }
            Event::SourceDue => {
                if let Some(guard) = self.handle.begin_auto_refresh() {
                    let reply = execute_source_refresh(
                        RefreshTrigger::Periodic,
                        false,
                        guard,
                        &state.config_engine,
                        &self.handle,
                        |next_hints| {
                            if let Some(ref mut net_guard) = state.network_guard {
                                net_guard.refresh_hints(next_hints)?;
                            }
                            Ok(())
                        },
                    )
                    .await;
                    if let Some(reply) = reply {
                        return self.restart_child_for_refresh(state, Some(reply)).await;
                    }
                }
                RuntimePhase::Running(Box::new(state))
            }
            Event::CnIpDue => {
                if let Some(guard) = self.handle.begin_auto_cn_ip_refresh() {
                    let current_cidrs = state
                        .network_guard
                        .as_ref()
                        .map(|g| g.current_cnip().to_vec())
                        .unwrap_or_default();
                    execute_cn_ip_refresh(
                        RefreshTrigger::Periodic,
                        false,
                        guard,
                        &self.opts.work_dir,
                        &state.resolved_cn_ip_urls,
                        &current_cidrs,
                        &self.cnip_fetcher,
                        &self.handle,
                        |next| {
                            if let Some(ref mut net_guard) = state.network_guard {
                                net_guard.refresh_cnip(next.to_vec())?;
                            }
                            Ok(())
                        },
                    )
                    .await;
                }
                RuntimePhase::Running(Box::new(state))
            }
            Event::Command(cmd) => {
                self.handle_running_command(
                    state,
                    cmd,
                    #[cfg(unix)]
                    sigterm,
                )
                .await
            }
        }
    }

    async fn handle_running_command(
        &mut self,
        mut state: RunningState,
        cmd: GatewayCommand,
        #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
    ) -> RuntimePhase {
        match cmd {
            GatewayCommand::StartGateway { guard } => {
                guard.complete(Ok(self.action_response(
                    "Gateway is already running".to_string(),
                    false,
                    false,
                    None,
                )));
                RuntimePhase::Running(Box::new(state))
            }
            GatewayCommand::StopGateway { guard } => {
                let had_capture = state.apply_network;
                ProcessSupervisor::terminate_child(&mut state.child).await;
                cleanup_running_tasks(&mut state).await;
                drop(state.network_guard);
                state.config.enabled = false;
                self.handle.set_sing_box_pid(None);
                self.publish_standby_observability(Some(&state.config));
                if let Err(err) = save_gateway_config(&self.opts.work_dir, &state.config) {
                    self.active_config = Some(state.config);
                    self.enter_error_state(err.to_string());
                    guard.complete(Err(err));
                    return RuntimePhase::Standby;
                }
                self.active_config = Some(state.config);
                self.handle
                    .set_lifecycle_state(GatewayLifecycleState::Stopped, None, false);
                guard.complete(Ok(self.action_response(
                    "Gateway stopped".to_string(),
                    false,
                    had_capture,
                    None,
                )));
                RuntimePhase::Standby
            }
            GatewayCommand::RestartSingBox { guard } => {
                ProcessSupervisor::terminate_child(&mut state.child).await;
                self.handle.set_sing_box_pid(None);
                match state.supervisor.spawn_child().await {
                    Ok(mut next_child) => {
                        if let Err(err) =
                            wait_health_window(&mut next_child, self.opts.start_health_window).await
                        {
                            ProcessSupervisor::terminate_child(&mut next_child).await;
                            cleanup_running_tasks(&mut state).await;
                            drop(state.network_guard);
                            self.enter_error_state(err.to_string());
                            guard.complete(Err(err));
                            return RuntimePhase::Standby;
                        }
                        let pid = next_child.id();
                        state.child = next_child;
                        self.handle.set_sing_box_pid(pid);
                        self.handle
                            .log_event("info", "sing-box restarted (nftables preserved)");
                        guard.complete(Ok(self.action_response(
                            "sing-box restarted (nftables preserved)".to_string(),
                            true,
                            false,
                            None,
                        )));
                        RuntimePhase::Running(Box::new(state))
                    }
                    Err(err) => {
                        cleanup_running_tasks(&mut state).await;
                        drop(state.network_guard);
                        self.enter_error_state(err.to_string());
                        guard.complete(Err(err));
                        RuntimePhase::Standby
                    }
                }
            }
            GatewayCommand::ApplyGatewayConfig { config, guard } => {
                self.handle_apply_config_running(state, *config, guard)
                    .await
            }
            GatewayCommand::InstallStandbySingBox { guard, .. } => {
                guard.complete(Err(CantoError::Conflict(
                    "gateway is running; use sing-box update for safe online binary update"
                        .to_string(),
                )));
                RuntimePhase::Running(Box::new(state))
            }
            GatewayCommand::RefreshSource { force, guard } => {
                let reply = execute_source_refresh(
                    RefreshTrigger::Manual,
                    force,
                    guard,
                    &state.config_engine,
                    &self.handle,
                    |next_hints| {
                        if let Some(ref mut net_guard) = state.network_guard {
                            net_guard.refresh_hints(next_hints)?;
                        }
                        Ok(())
                    },
                )
                .await;
                if let Some(reply) = reply {
                    return self.restart_child_for_refresh(state, Some(reply)).await;
                }
                RuntimePhase::Running(Box::new(state))
            }
            GatewayCommand::RefreshCnIp { force, guard } => {
                let current_cidrs = state
                    .network_guard
                    .as_ref()
                    .map(|g| g.current_cnip().to_vec())
                    .unwrap_or_default();
                execute_cn_ip_refresh(
                    RefreshTrigger::Manual,
                    force,
                    guard,
                    &self.opts.work_dir,
                    &state.resolved_cn_ip_urls,
                    &current_cidrs,
                    &self.cnip_fetcher,
                    &self.handle,
                    |next| {
                        if let Some(ref mut net_guard) = state.network_guard {
                            net_guard.refresh_cnip(next.to_vec())?;
                        }
                        Ok(())
                    },
                )
                .await;
                RuntimePhase::Running(Box::new(state))
            }
            GatewayCommand::UpdateSingBox {
                version,
                force,
                guard,
            } => {
                let client = match GitHubReleaseClient::new(
                    state.config.singbox.update.api_base_url.as_deref(),
                ) {
                    Ok(c) => c,
                    Err(err) => {
                        guard.complete(Err(err));
                        return RuntimePhase::Running(Box::new(state));
                    }
                };
                state.active_staging_task = Some(spawn_sing_box_update_staging(
                    state.binary_paths.clone(),
                    state.config.singbox.update.clone(),
                    state.config.singbox.config_path.clone(),
                    version,
                    force,
                    client,
                    self.handle.clone(),
                    guard,
                    state.staging_shutdown_rx.clone(),
                ));
                RuntimePhase::Running(Box::new(state))
            }
            GatewayCommand::ApplyStagedSingBox(switch) => {
                let plan = BinarySwitchPlan::for_update(
                    *switch,
                    state.binary_paths.clone(),
                    self.opts.work_dir.clone(),
                    state.config.singbox.config_path.clone(),
                    state.config.singbox.update.keep_backup,
                    self.handle.clone(),
                );
                self.run_binary_switch(
                    state,
                    plan,
                    #[cfg(unix)]
                    sigterm,
                )
                .await
            }
            GatewayCommand::RollbackSingBox { guard } => {
                let plan = BinarySwitchPlan::for_rollback(
                    guard,
                    state.binary_paths.clone(),
                    self.opts.work_dir.clone(),
                    state.config.singbox.config_path.clone(),
                    state.config.singbox.update.keep_backup,
                    self.handle.clone(),
                );
                self.run_binary_switch(
                    state,
                    plan,
                    #[cfg(unix)]
                    sigterm,
                )
                .await
            }
        }
    }

    async fn restart_child_for_refresh(
        &mut self,
        mut state: RunningState,
        reply: Option<PendingRefreshReply>,
    ) -> RuntimePhase {
        info!("Source refresh applied; restarting sing-box");
        ProcessSupervisor::terminate_child(&mut state.child).await;
        self.handle.set_sing_box_pid(None);
        state.pending_refresh_reply = reply;
        match state.supervisor.spawn_child().await {
            Ok(child) => {
                let pid = child.id();
                state.child = child;
                self.handle.set_sing_box_pid(pid);
                if let Some(pending) = state.pending_refresh_reply.take() {
                    pending.resolve(true, pid);
                }
                RuntimePhase::Running(Box::new(state))
            }
            Err(err) => {
                drop(state.pending_refresh_reply.take());
                cleanup_running_tasks(&mut state).await;
                drop(state.network_guard);
                if !self.opts.web_gateway_mode {
                    return RuntimePhase::Shutdown(Err(err));
                }
                self.enter_error_state(err.to_string());
                RuntimePhase::Standby
            }
        }
    }

    async fn run_binary_switch(
        &mut self,
        mut state: RunningState,
        plan: BinarySwitchPlan,
        #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
    ) -> RuntimePhase {
        let mut handle_pid = |pid| self.handle.set_sing_box_pid(pid);
        let outcome = execute_binary_switch(
            plan,
            state.child,
            self.opts.binary_switch_health_window,
            #[cfg(unix)]
            sigterm,
            async || state.supervisor.spawn_child().await,
            async |c| ProcessSupervisor::terminate_child(c).await,
            &mut handle_pid,
        )
        .await;

        match outcome {
            Ok(SwitchOutcome::Continue(next_child)) => {
                state.child = next_child;
                RuntimePhase::Running(Box::new(state))
            }
            Ok(SwitchOutcome::Shutdown) => {
                cleanup_staging_task(&state.staging_shutdown_tx, &mut state.active_staging_task)
                    .await;
                drop(state.network_guard);
                RuntimePhase::Shutdown(Ok(()))
            }
            Err(err) => {
                cleanup_staging_task(&state.staging_shutdown_tx, &mut state.active_staging_task)
                    .await;
                drop(state.network_guard);
                if !self.opts.web_gateway_mode {
                    return RuntimePhase::Shutdown(Err(err));
                }
                self.enter_error_state(err.to_string());
                RuntimePhase::Standby
            }
        }
    }
}

pub(super) async fn cleanup_running_tasks(state: &mut RunningState) {
    cleanup_staging_task(&state.staging_shutdown_tx, &mut state.active_staging_task).await;
}

async fn cleanup_staging_task(
    staging_shutdown_tx: &watch::Sender<bool>,
    active_staging_task: &mut Option<tokio::task::JoinHandle<()>>,
) {
    let _ = staging_shutdown_tx.send(true);
    if let Some(mut task) = active_staging_task.take()
        && tokio::time::timeout(Duration::from_secs(5), &mut task)
            .await
            .is_err()
    {
        task.abort();
        let _ = task.await;
    }
}

async fn recv_cmd_or_pending(cmd_rx: &mut mpsc::Receiver<GatewayCommand>) -> GatewayCommand {
    match cmd_rx.recv().await {
        Some(cmd) => cmd,
        None => {
            std::future::pending::<()>().await;
            unreachable!()
        }
    }
}

async fn sleep_until_opt(deadline: Option<tokio::time::Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    } else {
        std::future::pending::<()>().await;
    }
}
