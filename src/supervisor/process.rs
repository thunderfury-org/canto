use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::select;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{error, info, warn};

use crate::config::validator::ConfigValidator;
use crate::control::{
    CnIpInflightGuard, GatewayCommand, LogRingBuffer, LogSource, PendingRefreshReply,
    PendingSingBoxSwitch, SingBoxInflightGuard, SourceInflightGuard,
};
use crate::error::{CantoError, Result};
use crate::singbox::{
    BinaryProbe, SingBoxBinaryPaths, probe_binary_version, resolve_binary_paths,
    warn_if_legacy_version,
};
use crate::supervisor::switch::{BinarySwitchPlan, SwitchOutcome, execute_binary_switch};

/// Default post-restart health observation window for **sing-box binary** updates and rollbacks.
pub const DEFAULT_HEALTH_WINDOW: Duration = Duration::from_secs(10);

pub enum SupervisorTick {
    SourceRefresh,
    ManualSourceRefresh {
        force: bool,
        guard: SourceInflightGuard,
    },
    CnIpRefresh,
    ManualCnIpRefresh {
        force: bool,
        guard: CnIpInflightGuard,
    },
    CnIpFileReload,
    ManualSingBoxUpdate {
        version: Option<String>,
        force: bool,
        guard: SingBoxInflightGuard,
    },
    ApplyStagedSingBox(Box<PendingSingBoxSwitch>),
    ManualSingBoxRollback {
        guard: SingBoxInflightGuard,
    },
}

pub enum TickAction {
    Continue,
    RestartSingBox(Option<PendingRefreshReply>),
    SwitchSingBoxBinary(Box<BinarySwitchPlan>),
}

pub struct ProcessSupervisor {
    binary_paths: SingBoxBinaryPaths,
    config_path: PathBuf,
    work_dir: PathBuf,
    health_window: Duration,
    log_buffer: Option<Arc<LogRingBuffer>>,
}

impl ProcessSupervisor {
    pub fn new(binary: PathBuf, config_path: PathBuf, work_dir: PathBuf) -> Self {
        let binary_paths = resolve_binary_paths(&binary, &work_dir);
        Self {
            binary_paths,
            config_path,
            work_dir,
            health_window: DEFAULT_HEALTH_WINDOW,
            log_buffer: None,
        }
    }

    pub fn with_log_buffer(mut self, log_buffer: Arc<LogRingBuffer>) -> Self {
        self.log_buffer = Some(log_buffer);
        self
    }

    pub fn with_health_window(mut self, window: Duration) -> Self {
        self.health_window = window;
        self
    }

    pub fn binary_paths(&self) -> &SingBoxBinaryPaths {
        &self.binary_paths
    }

    /// Checks if the effective sing-box binary is available and executable, warning (without
    /// blocking) when an existing binary is `< 1.14.0` or reports an unparseable version string.
    pub fn verify_binary(&self) -> Result<BinaryProbe> {
        let binary = self.binary_paths.effective_binary();
        let probe = probe_binary_version(&binary)?;
        warn_if_legacy_version(&binary, &probe);
        Ok(probe)
    }

    /// Runs `<binary> check -c <config_path>` to validate configuration syntax
    pub fn check_config(&self, config: Option<&Path>) -> Result<()> {
        let target_config = config.unwrap_or(&self.config_path);
        crate::config::validator::SingBoxValidator::from_paths(self.binary_paths.clone())
            .validate_config(target_config)
    }

    /// Spawns sing-box and supervises its lifecycle until interrupt or exit.
    ///
    /// Callers must verify the binary and check the config before applying
    /// network rules and invoking this method.
    pub async fn run_supervised(&self) -> Result<()> {
        self.run_supervised_with_control(
            || None,
            || None,
            None,
            |_| {},
            async |_| TickAction::Continue,
        )
        .await
    }

    /// Supervises sing-box with dynamic source and CN IP refresh deadlines, optional
    /// in-process control command channel, child PID notifications, and `SIGHUP` handling on Unix.
    ///
    /// Keeps persistent signal receivers across ticks and races `on_tick` against
    /// `SIGINT`/`SIGTERM` so shutdown signals are never dropped during HTTP fetches.
    pub async fn run_supervised_with_control<DS, DC, C, F>(
        &self,
        mut next_source_deadline: DS,
        mut next_cnip_deadline: DC,
        mut cmd_rx: Option<mpsc::Receiver<GatewayCommand>>,
        mut on_child_started: C,
        mut on_tick: F,
    ) -> Result<()>
    where
        DS: FnMut() -> Option<Instant>,
        DC: FnMut() -> Option<Instant>,
        C: FnMut(Option<u32>),
        F: AsyncFnMut(SupervisorTick) -> TickAction,
    {
        let mut pending_reply: Option<PendingRefreshReply> = None;

        #[cfg(unix)]
        let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .map_err(|e| CantoError::Process(format!("Failed to listen for SIGTERM: {e}")))?;
        #[cfg(unix)]
        let mut sighup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
            .map_err(|e| CantoError::Process(format!("Failed to listen for SIGHUP: {e}")))?;

        'outer: loop {
            let mut child = match self.spawn_child().await {
                Ok(child) => child,
                Err(e) => {
                    on_child_started(None);
                    drop(pending_reply.take());
                    return Err(e);
                }
            };
            let pid = child.id();
            on_child_started(pid);
            if let Some(reply) = pending_reply.take() {
                reply.resolve(true, pid);
            }

            loop {
                let source_deadline = next_source_deadline();
                let cnip_deadline = next_cnip_deadline();
                #[cfg(unix)]
                let event = Self::wait_for_event(
                    &mut child,
                    source_deadline,
                    cnip_deadline,
                    cmd_rx.as_mut(),
                    &mut sigterm,
                    &mut sighup,
                )
                .await;
                #[cfg(not(unix))]
                let event = Self::wait_for_event(
                    &mut child,
                    source_deadline,
                    cnip_deadline,
                    cmd_rx.as_mut(),
                )
                .await;

                let event = match event {
                    Ok(ev) => ev,
                    Err(e) => {
                        on_child_started(None);
                        return Err(e);
                    }
                };

                let Some(tick) = event else {
                    on_child_started(None);
                    return Ok(());
                };

                #[cfg(unix)]
                let action = {
                    select! {
                        action = on_tick(tick) => Some(action),
                        _ = tokio::signal::ctrl_c() => {
                            info!("Received SIGINT (Ctrl+C) during refresh. Terminating sing-box gracefully...");
                            Self::terminate_child(&mut child).await;
                            None
                        }
                        _ = sigterm.recv() => {
                            info!("Received SIGTERM during refresh. Terminating sing-box gracefully...");
                            Self::terminate_child(&mut child).await;
                            None
                        }
                    }
                };
                #[cfg(not(unix))]
                let action = {
                    select! {
                        action = on_tick(tick) => Some(action),
                        _ = tokio::signal::ctrl_c() => {
                            info!("Received SIGINT (Ctrl+C) during refresh. Terminating sing-box gracefully...");
                            Self::terminate_child(&mut child).await;
                            None
                        }
                    }
                };

                match action {
                    Some(TickAction::RestartSingBox(reply)) => {
                        info!("Source refresh applied; restarting sing-box");
                        Self::terminate_child(&mut child).await;
                        on_child_started(None);
                        pending_reply = reply;
                        break;
                    }
                    Some(TickAction::SwitchSingBoxBinary(plan)) => {
                        let outcome = execute_binary_switch(
                            *plan,
                            child,
                            self.health_window,
                            #[cfg(unix)]
                            &mut sigterm,
                            async || self.spawn_child().await,
                            async |c| Self::terminate_child(c).await,
                            &mut on_child_started,
                        )
                        .await?;
                        match outcome {
                            SwitchOutcome::Continue(next_child) => {
                                child = next_child;
                            }
                            SwitchOutcome::Shutdown => {
                                break 'outer Ok(());
                            }
                        }
                    }
                    Some(TickAction::Continue) => {}
                    None => {
                        on_child_started(None);
                        return Ok(());
                    }
                }
            }
        }
    }

    #[cfg(unix)]
    async fn wait_for_event(
        child: &mut Child,
        source_deadline: Option<Instant>,
        cnip_deadline: Option<Instant>,
        cmd_rx: Option<&mut mpsc::Receiver<GatewayCommand>>,
        sigterm: &mut tokio::signal::unix::Signal,
        sighup: &mut tokio::signal::unix::Signal,
    ) -> Result<Option<SupervisorTick>> {
        select! {
            status = child.wait() => {
                Self::map_exit_status(status)?;
                Ok(None)
            }
            _ = tokio::signal::ctrl_c() => {
                info!("Received SIGINT (Ctrl+C). Terminating sing-box gracefully...");
                Self::terminate_child(child).await;
                Ok(None)
            }
            _ = sigterm.recv() => {
                info!("Received SIGTERM. Terminating sing-box gracefully...");
                Self::terminate_child(child).await;
                Ok(None)
            }
            _ = sighup.recv() => Ok(Some(SupervisorTick::CnIpFileReload)),
            cmd = recv_supported_command(cmd_rx) => Ok(Some(cmd)),
            _ = sleep_until_opt(source_deadline) => Ok(Some(SupervisorTick::SourceRefresh)),
            _ = sleep_until_opt(cnip_deadline) => Ok(Some(SupervisorTick::CnIpRefresh)),
        }
    }

    #[cfg(not(unix))]
    async fn wait_for_event(
        child: &mut Child,
        source_deadline: Option<Instant>,
        cnip_deadline: Option<Instant>,
        cmd_rx: Option<&mut mpsc::Receiver<GatewayCommand>>,
    ) -> Result<Option<SupervisorTick>> {
        select! {
            status = child.wait() => {
                Self::map_exit_status(status)?;
                Ok(None)
            }
            _ = tokio::signal::ctrl_c() => {
                info!("Received SIGINT (Ctrl+C). Terminating sing-box gracefully...");
                Self::terminate_child(child).await;
                Ok(None)
            }
            cmd = recv_supported_command(cmd_rx) => Ok(Some(cmd)),
            _ = sleep_until_opt(source_deadline) => Ok(Some(SupervisorTick::SourceRefresh)),
            _ = sleep_until_opt(cnip_deadline) => Ok(Some(SupervisorTick::CnIpRefresh)),
        }
    }

    pub(crate) async fn spawn_child(&self) -> Result<Child> {
        if !self.config_path.exists() {
            return Err(CantoError::Config(format!(
                "Config file '{}' does not exist. Did you generate it first?",
                self.config_path.display()
            )));
        }

        tokio::fs::create_dir_all(&self.work_dir).await?;

        let config_arg = self.config_path.to_str().ok_or_else(|| {
            CantoError::Config(format!(
                "Config path is not valid UTF-8: {}",
                self.config_path.display()
            ))
        })?;

        let binary = self.binary_paths.effective_binary();
        info!(
            "Starting sing-box child process: {} run -c {}",
            binary.display(),
            config_arg
        );

        let mut child = Command::new(&binary)
            .args(["run", "-c", config_arg])
            .current_dir(&self.work_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| CantoError::Process(format!("Failed to spawn sing-box: {e}")))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        if let Some(stdout) = stdout {
            let log_buffer = self.log_buffer.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    info!(target: "sing_box", "{line}");
                    if let Some(ref buf) = log_buffer {
                        buf.push(LogSource::SingBox, "info", line);
                    }
                }
            });
        }

        if let Some(stderr) = stderr {
            let log_buffer = self.log_buffer.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    warn!(target: "sing_box", "{line}");
                    if let Some(ref buf) = log_buffer {
                        buf.push(LogSource::SingBox, "warn", line);
                    }
                }
            });
        }

        Ok(child)
    }

    pub(crate) fn map_exit_status(status: std::io::Result<std::process::ExitStatus>) -> Result<()> {
        match status {
            Ok(exit_status) => {
                if exit_status.success() {
                    info!("sing-box process exited normally");
                    Ok(())
                } else {
                    let code = exit_status.code().unwrap_or(-1);
                    error!("sing-box process crashed or exited with code {code}");
                    Err(CantoError::Process(format!(
                        "sing-box exited with code {code}"
                    )))
                }
            }
            Err(e) => {
                error!("Error waiting for sing-box: {e}");
                Err(CantoError::Process(e.to_string()))
            }
        }
    }

    pub(crate) async fn terminate_child(child: &mut Child) {
        #[cfg(unix)]
        {
            if let Some(pid) = child.id() {
                let _ = Command::new("kill")
                    .args(["-TERM", &pid.to_string()])
                    .status()
                    .await;
                if tokio::time::timeout(Duration::from_secs(5), child.wait())
                    .await
                    .is_ok()
                {
                    info!("sing-box process terminated");
                    return;
                }
            }
        }

        if let Err(e) = child.kill().await {
            warn!("Failed to kill sing-box child process: {e}");
        }
        let _ = child.wait().await;
        info!("sing-box process terminated");
    }
}

fn map_command(cmd: GatewayCommand) -> Option<SupervisorTick> {
    match cmd {
        GatewayCommand::RefreshSource { force, guard } => {
            Some(SupervisorTick::ManualSourceRefresh { force, guard })
        }
        GatewayCommand::RefreshCnIp { force, guard } => {
            Some(SupervisorTick::ManualCnIpRefresh { force, guard })
        }
        GatewayCommand::UpdateSingBox {
            version,
            force,
            guard,
        } => Some(SupervisorTick::ManualSingBoxUpdate {
            version,
            force,
            guard,
        }),
        GatewayCommand::ApplyStagedSingBox(switch) => {
            Some(SupervisorTick::ApplyStagedSingBox(switch))
        }
        GatewayCommand::RollbackSingBox { guard } => {
            Some(SupervisorTick::ManualSingBoxRollback { guard })
        }
        GatewayCommand::StartGateway { guard }
        | GatewayCommand::StopGateway { guard }
        | GatewayCommand::RestartSingBox { guard }
        | GatewayCommand::ApplyGatewayConfig { guard, .. }
        | GatewayCommand::InstallStandbySingBox { guard, .. } => {
            guard.complete(Err(CantoError::Conflict(
                "lifecycle commands require GatewayRuntime".to_string(),
            )));
            None
        }
        GatewayCommand::RefreshNetwork { guard, .. } => {
            guard.complete(Err(CantoError::Conflict(
                "network refresh requires GatewayRuntime".to_string(),
            )));
            None
        }
    }
}

async fn sleep_until_opt(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    } else {
        std::future::pending::<()>().await;
    }
}

async fn recv_supported_command(
    mut cmd_rx: Option<&mut mpsc::Receiver<GatewayCommand>>,
) -> SupervisorTick {
    loop {
        let Some(rx) = cmd_rx.as_mut() else {
            std::future::pending::<()>().await;
            unreachable!()
        };
        let Some(cmd) = rx.recv().await else {
            std::future::pending::<()>().await;
            unreachable!()
        };
        if let Some(tick) = map_command(cmd) {
            return tick;
        }
    }
}

impl crate::config::validator::ConfigValidator for ProcessSupervisor {
    fn validate_config(&self, path: &Path) -> Result<()> {
        self.check_config(Some(path))
    }
}
