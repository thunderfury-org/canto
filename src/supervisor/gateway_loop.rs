use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tokio::process::Child;
use tokio::select;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tracing::{info, warn};

use crate::config::{
    GatewayConfig, HttpFetcher, NetworkSettings, RuntimeConfigEngine, StartupLoadSource,
    load_gateway_config, save_gateway_config,
};
use crate::control::{
    ConfigChangeTier, DEFAULT_RECOVERY_BACKOFF_STEPS, DEFAULT_RECOVERY_STABILITY_WINDOW,
    GatewayActionResponse, GatewayCommand, GatewayControlHandle, GatewayLifecycleState,
    InitialLifecycleConfig, InitialStatusConfig, PendingRefreshReply, RecoveryMode, RecoveryPolicy,
    RecoveryTrigger, RefreshTrigger, execute_cn_ip_refresh, execute_cn_ip_sighup_reload,
    execute_source_refresh, spawn_sing_box_update_staging,
};
use crate::error::{CantoError, Result};
use crate::network::{CN_IP_CANDIDATE_TIMEOUT, NetlinkRecvError, NetworkGuard};
use crate::singbox::{GitHubReleaseClient, SingBoxBinaryPaths};
use crate::supervisor::gateway_apply::{build_initial_status_parts, wait_health_window};
use crate::supervisor::network_watch::{NetworkWatcherState, execute_network_refresh_for_state};
use crate::supervisor::process::{DEFAULT_HEALTH_WINDOW, ProcessSupervisor};
use crate::supervisor::recovery::{AutoAttemptSource, BootAction};
use crate::supervisor::switch::{BinarySwitchPlan, SwitchOutcome, execute_binary_switch};
use crate::time::now_unix_secs;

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
    pub recovery_backoff_steps: Vec<Duration>,
    pub recovery_stability_window: Duration,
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
            recovery_backoff_steps: DEFAULT_RECOVERY_BACKOFF_STEPS.to_vec(),
            recovery_stability_window: DEFAULT_RECOVERY_STABILITY_WINDOW,
        }
    }
}

pub(super) struct RunningState {
    pub(super) config: GatewayConfig,
    pub(super) supervisor: ProcessSupervisor,
    pub(super) binary_paths: SingBoxBinaryPaths,
    pub(super) config_engine: RuntimeConfigEngine,
    pub(super) network_guard: Option<NetworkGuard>,
    pub(super) network_watcher: NetworkWatcherState,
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
    boot_action: BootAction,
    initial_error: Option<String>,
}

impl GatewayRuntime {
    pub fn init(opts: GatewayRuntimeOptions) -> Result<(Self, GatewayControlHandle)> {
        fs::create_dir_all(&opts.work_dir)?;
        let cnip_fetcher = HttpFetcher::default().with_timeout(CN_IP_CANDIDATE_TIMEOUT);

        let (active_config, lifecycle, last_error, boot_action) = match load_gateway_config(
            &opts.work_dir,
        ) {
            Ok(Some(cfg)) => {
                if !cfg.enabled {
                    if !opts.web_gateway_mode {
                        return Err(CantoError::Config(
                                "gateway.json has enabled=false; set enabled=true or enable [web].gateway"
                                    .to_string(),
                            ));
                    }
                    let _ = NetworkGuard::teardown_manual(&cfg.network);
                    (
                        Some(cfg),
                        GatewayLifecycleState::Stopped,
                        None,
                        BootAction::StayStandby,
                    )
                } else if let Err(err) = cfg.validate_for_start() {
                    if !opts.web_gateway_mode {
                        return Err(err);
                    }
                    let _ = NetworkGuard::teardown_manual(&cfg.network);
                    (
                        Some(cfg),
                        GatewayLifecycleState::Error,
                        Some(err.to_string()),
                        BootAction::StayStandby,
                    )
                } else {
                    let action = if cfg.startup_delay_secs > 0 {
                        BootAction::StartupDelay
                    } else {
                        BootAction::StartImmediately
                    };
                    (Some(cfg), GatewayLifecycleState::Stopped, None, action)
                }
            }
            Ok(None) => {
                if !opts.web_gateway_mode {
                    return Err(CantoError::Config(format!(
                        "Gateway config '{}' not found; create work_dir/gateway.json or enable [web].gateway = true",
                        crate::config::gateway_config_path(&opts.work_dir).display()
                    )));
                }
                let _ = NetworkGuard::teardown_manual(&NetworkSettings::default());
                (
                    None,
                    GatewayLifecycleState::Uninitialized,
                    None,
                    BootAction::StayStandby,
                )
            }
            Err(err) => {
                if !opts.web_gateway_mode {
                    return Err(err);
                }
                let _ = NetworkGuard::teardown_manual(&NetworkSettings::default());
                (
                    None,
                    GatewayLifecycleState::Error,
                    Some(err.to_string()),
                    BootAction::StayStandby,
                )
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

        let initial_startup_delay_secs = active_config
            .as_ref()
            .map(|c| c.startup_delay_secs)
            .unwrap_or(0);
        handle.configure_recovery(
            RecoveryPolicy {
                backoff_steps: opts.recovery_backoff_steps.clone(),
                stability_window: opts.recovery_stability_window,
            },
            initial_startup_delay_secs,
        );
        if boot_action == BootAction::StartupDelay {
            handle.schedule_startup_delay(
                initial_startup_delay_secs,
                Instant::now(),
                now_unix_secs(),
            );
        }

        Ok((
            Self {
                opts,
                handle: handle.clone(),
                cmd_rx,
                cnip_fetcher,
                active_config,
                boot_action,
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

        let mut phase = match self.boot_action {
            BootAction::StartImmediately => {
                self.execute_automatic_start_attempt(
                    AutoAttemptSource::BootInitial,
                    #[cfg(unix)]
                    &mut sigterm,
                )
                .await
            }
            BootAction::StartupDelay => {
                info!(
                    "Gateway cold-start delayed by {}s; keeping control socket online",
                    self.active_config
                        .as_ref()
                        .map(|c| c.startup_delay_secs)
                        .unwrap_or(0)
                );
                RuntimePhase::Standby
            }
            BootAction::StayStandby => {
                if let Some(ref err) = self.initial_error {
                    warn!("Gateway entered Error standby on boot: {err}");
                }
                RuntimePhase::Standby
            }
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
        let notify = self.handle.lifecycle_free_notify();
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let (recovery_deadline, wait_lifecycle_free) = self.handle.standby_recovery_wait();

        enum StandbyEvent {
            Shutdown,
            Command(Option<GatewayCommand>),
            RecoveryDue,
            LifecycleSlotFreed,
        }

        let event = {
            #[cfg(unix)]
            {
                select! {
                    _ = tokio::signal::ctrl_c() => StandbyEvent::Shutdown,
                    _ = sigterm.recv() => StandbyEvent::Shutdown,
                    cmd = self.cmd_rx.recv() => StandbyEvent::Command(cmd),
                    _ = sleep_until_opt(recovery_deadline) => StandbyEvent::RecoveryDue,
                    _ = async {
                        if wait_lifecycle_free {
                            notified.await;
                        } else {
                            std::future::pending::<()>().await;
                        }
                    } => StandbyEvent::LifecycleSlotFreed,
                }
            }
            #[cfg(not(unix))]
            {
                select! {
                    _ = tokio::signal::ctrl_c() => StandbyEvent::Shutdown,
                    cmd = self.cmd_rx.recv() => StandbyEvent::Command(cmd),
                    _ = sleep_until_opt(recovery_deadline) => StandbyEvent::RecoveryDue,
                    _ = async {
                        if wait_lifecycle_free {
                            notified.await;
                        } else {
                            std::future::pending::<()>().await;
                        }
                    } => StandbyEvent::LifecycleSlotFreed,
                }
            }
        };

        let cmd = match event {
            StandbyEvent::Shutdown => return RuntimePhase::Shutdown(Ok(())),
            StandbyEvent::LifecycleSlotFreed => return RuntimePhase::Standby,
            StandbyEvent::RecoveryDue => {
                let source = match self.handle.recovery_mode() {
                    RecoveryMode::StartupDelay => AutoAttemptSource::StartupDelay,
                    RecoveryMode::BackoffRetry => AutoAttemptSource::BackoffRetry,
                    RecoveryMode::Idle => return RuntimePhase::Standby,
                };
                return self
                    .execute_automatic_start_attempt(
                        source,
                        #[cfg(unix)]
                        sigterm,
                    )
                    .await;
            }
            StandbyEvent::Command(Some(cmd)) => cmd,
            StandbyEvent::Command(None) => return RuntimePhase::Shutdown(Ok(())),
        };

        match cmd {
            GatewayCommand::StartGateway { guard } => {
                self.handle_start_gateway(
                    guard,
                    #[cfg(unix)]
                    sigterm,
                )
                .await
            }
            GatewayCommand::StopGateway { guard } => self.handle_stop_gateway_standby(guard).await,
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
            GatewayCommand::RefreshNetwork { guard, .. } => {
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

    async fn step_running(
        &mut self,
        mut state: RunningState,
        #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
        #[cfg(unix)] sighup: &mut tokio::signal::unix::Signal,
    ) -> RuntimePhase {
        let source_deadline = self.handle.next_source_deadline();
        let cnip_deadline = self.handle.next_cn_ip_deadline();
        let stability_deadline = self.handle.next_recovery_stability_deadline();
        let netlink_deadline = state.network_watcher.next_deadline();

        enum Event {
            ChildExited(std::io::Result<std::process::ExitStatus>),
            Shutdown,
            Sighup,
            Command(GatewayCommand),
            SourceDue,
            CnIpDue,
            StabilityReached,
            NetlinkChanged(std::result::Result<(), NetlinkRecvError>),
            NetlinkDue,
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
                    _ = sleep_until_opt(stability_deadline) => Event::StabilityReached,
                    nl = state.network_watcher.recv_event() => Event::NetlinkChanged(nl),
                    _ = sleep_until_opt(netlink_deadline) => Event::NetlinkDue,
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
                    _ = sleep_until_opt(stability_deadline) => Event::StabilityReached,
                    nl = state.network_watcher.recv_event() => Event::NetlinkChanged(nl),
                    _ = sleep_until_opt(netlink_deadline) => Event::NetlinkDue,
                }
            }
        };

        match event {
            Event::Shutdown => {
                ProcessSupervisor::terminate_child(&mut state.child).await;
                cleanup_running_tasks(&mut state).await;
                self.handle.set_sing_box_pid(None);
                state.network_watcher.stop(&self.handle);
                self.handle
                    .reset_network_standby(Some("gateway is not running".to_string()));
                drop(state.network_guard);
                RuntimePhase::Shutdown(Ok(()))
            }
            Event::StabilityReached => {
                self.handle.mark_recovery_stable();
                RuntimePhase::Running(Box::new(state))
            }
            Event::NetlinkChanged(res) => {
                state
                    .network_watcher
                    .handle_recv_result(res, Instant::now(), &self.handle);
                RuntimePhase::Running(Box::new(state))
            }
            Event::NetlinkDue => {
                if state.network_watcher.take_if_due(Instant::now())
                    && let Some(guard) = self.handle.begin_auto_network_refresh()
                {
                    execute_network_refresh_for_state(
                        &mut state,
                        RefreshTrigger::Netlink,
                        false,
                        guard,
                        &self.handle,
                        self.opts.no_network,
                    )
                    .await;
                }
                RuntimePhase::Running(Box::new(state))
            }
            Event::ChildExited(status) => {
                cleanup_running_tasks(&mut state).await;
                state.network_watcher.stop(&self.handle);
                self.handle
                    .reset_network_standby(Some("gateway is not running".to_string()));
                drop(state.network_guard);
                self.handle.set_sing_box_pid(None);
                match ProcessSupervisor::map_exit_status(status) {
                    Ok(()) if !self.opts.web_gateway_mode => RuntimePhase::Shutdown(Ok(())),
                    Ok(()) => {
                        self.enter_recoverable_error(
                            "sing-box exited unexpectedly with code 0".to_string(),
                            RecoveryTrigger::ChildExit,
                            false,
                        );
                        RuntimePhase::Standby
                    }
                    Err(err) if !self.opts.web_gateway_mode => RuntimePhase::Shutdown(Err(err)),
                    Err(err) => {
                        self.enter_recoverable_error(
                            err.to_string(),
                            RecoveryTrigger::ChildExit,
                            false,
                        );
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
                self.active_config = Some(state.config.clone());
                if let Err(err) = save_gateway_config(&self.opts.work_dir, &state.config) {
                    self.cancel_and_enter_error_state(err.to_string());
                    guard.complete(Err(err));
                    return RuntimePhase::Standby;
                }
                self.handle.cancel_recovery();
                self.publish_standby_observability(Some(&state.config));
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
                            self.enter_error_for_mode(
                                err.to_string(),
                                RecoveryTrigger::RuntimeFailure,
                            );
                            guard.complete(Err(err));
                            return RuntimePhase::Standby;
                        }
                        let pid = next_child.id();
                        state.child = next_child;
                        self.handle.set_sing_box_pid(pid);
                        self.handle.on_recovery_entered_running(Instant::now());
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
                        self.enter_error_for_mode(err.to_string(), RecoveryTrigger::RuntimeFailure);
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
            GatewayCommand::RefreshNetwork { force, guard } => {
                execute_network_refresh_for_state(
                    &mut state,
                    RefreshTrigger::Manual,
                    force,
                    guard,
                    &self.handle,
                    self.opts.no_network,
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
                self.handle.on_recovery_entered_running(Instant::now());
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
                self.enter_recoverable_error(
                    err.to_string(),
                    RecoveryTrigger::RuntimeFailure,
                    false,
                );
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
                self.handle.on_recovery_entered_running(Instant::now());
                RuntimePhase::Running(Box::new(state))
            }
            Ok(SwitchOutcome::Shutdown) => {
                cleanup_staging_task(&state.staging_shutdown_tx, &mut state.active_staging_task)
                    .await;
                state.network_watcher.stop(&self.handle);
                self.handle
                    .reset_network_standby(Some("gateway is not running".to_string()));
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
                self.enter_recoverable_error(
                    err.to_string(),
                    RecoveryTrigger::RuntimeFailure,
                    false,
                );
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
