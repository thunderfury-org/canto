use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::select;
use tokio::sync::mpsc;
use tokio::time::{Instant, Interval, MissedTickBehavior};
use tracing::{error, info, warn};

use crate::config::validator::ConfigValidator;
use crate::control::{GatewayCommand, InflightGuard, PendingRefreshReply};
use crate::error::{CantoError, Result};

pub enum SupervisorTick {
    SourceRefresh,
    ManualSourceRefresh { force: bool, guard: InflightGuard },
    CnIpRefresh,
    CnIpFileReload,
}

pub enum TickAction {
    Continue,
    RestartSingBox(Option<PendingRefreshReply>),
}

pub struct ProcessSupervisor {
    binary: PathBuf,
    config_path: PathBuf,
    work_dir: PathBuf,
}

impl ProcessSupervisor {
    pub fn new(binary: PathBuf, config_path: PathBuf, work_dir: PathBuf) -> Self {
        Self {
            binary,
            config_path,
            work_dir,
        }
    }

    /// Checks if the sing-box binary is available and executable
    pub fn verify_binary(&self) -> Result<()> {
        let which_check = std::process::Command::new(&self.binary)
            .arg("version")
            .output();

        match which_check {
            Ok(output) if output.status.success() => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let first_line = version_str.lines().next().unwrap_or("sing-box");
                info!("Found sing-box: {first_line}");
                Ok(())
            }
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Err(CantoError::Process(format!(
                    "sing-box binary returned error status: {stderr}"
                )))
            }
            Err(_) => Err(CantoError::SingBoxNotFound(self.binary.clone())),
        }
    }

    /// Runs `sing-box check -c <config_path>` to validate configuration syntax
    pub fn check_config(&self, config: Option<&Path>) -> Result<()> {
        let target_config = config.unwrap_or(&self.config_path);
        crate::config::validator::SingBoxValidator::new(self.binary.clone())
            .validate_config(target_config)
    }

    /// Spawns sing-box and supervises its lifecycle until interrupt or exit.
    ///
    /// Callers must verify the binary and check the config before applying
    /// network rules and invoking this method.
    pub async fn run_supervised(&self) -> Result<()> {
        self.run_supervised_with_control(
            || None,
            None,
            None,
            |_| {},
            async |_| TickAction::Continue,
        )
        .await
    }

    /// Supervises sing-box with a dynamic source refresh deadline, optional in-process
    /// control command channel, child PID notifications, and `SIGHUP` handling on Unix.
    ///
    /// Keeps persistent signal receivers across ticks and races `on_tick` against
    /// `SIGINT`/`SIGTERM` so shutdown signals are never dropped during HTTP fetches.
    pub async fn run_supervised_with_control<D, C, F>(
        &self,
        mut next_source_deadline: D,
        cnip_interval: Option<Duration>,
        mut cmd_rx: Option<mpsc::Receiver<GatewayCommand>>,
        mut on_child_started: C,
        mut on_tick: F,
    ) -> Result<()>
    where
        D: FnMut() -> Option<Instant>,
        C: FnMut(Option<u32>),
        F: AsyncFnMut(SupervisorTick) -> TickAction,
    {
        let mut cnip_timer = make_interval(cnip_interval);
        let mut pending_reply: Option<PendingRefreshReply> = None;

        #[cfg(unix)]
        let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .map_err(|e| CantoError::Process(format!("Failed to listen for SIGTERM: {e}")))?;
        #[cfg(unix)]
        let mut sighup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
            .map_err(|e| CantoError::Process(format!("Failed to listen for SIGHUP: {e}")))?;

        loop {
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
                #[cfg(unix)]
                let event = Self::wait_for_event(
                    &mut child,
                    source_deadline,
                    cnip_timer.as_mut(),
                    cmd_rx.as_mut(),
                    &mut sigterm,
                    &mut sighup,
                )
                .await;
                #[cfg(not(unix))]
                let event = Self::wait_for_event(
                    &mut child,
                    source_deadline,
                    cnip_timer.as_mut(),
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
        cnip_timer: Option<&mut Interval>,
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
            cmd = recv_command(cmd_rx) => Ok(Some(SupervisorTick::ManualSourceRefresh {
                force: cmd.force,
                guard: cmd.guard,
            })),
            _ = sleep_until_opt(source_deadline) => Ok(Some(SupervisorTick::SourceRefresh)),
            _ = next_tick(cnip_timer) => Ok(Some(SupervisorTick::CnIpRefresh)),
        }
    }

    #[cfg(not(unix))]
    async fn wait_for_event(
        child: &mut Child,
        source_deadline: Option<Instant>,
        cnip_timer: Option<&mut Interval>,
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
            cmd = recv_command(cmd_rx) => Ok(Some(SupervisorTick::ManualSourceRefresh {
                force: cmd.force,
                guard: cmd.guard,
            })),
            _ = sleep_until_opt(source_deadline) => Ok(Some(SupervisorTick::SourceRefresh)),
            _ = next_tick(cnip_timer) => Ok(Some(SupervisorTick::CnIpRefresh)),
        }
    }

    async fn spawn_child(&self) -> Result<Child> {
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

        info!(
            "Starting sing-box child process: {} run -c {}",
            self.binary.display(),
            config_arg
        );

        let mut child = Command::new(&self.binary)
            .args(["run", "-c", config_arg])
            .current_dir(&self.work_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| CantoError::Process(format!("Failed to spawn sing-box: {e}")))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        if let Some(stdout) = stdout {
            tokio::spawn(async move {
                let mut reader = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    info!(target: "sing_box", "{line}");
                }
            });
        }

        if let Some(stderr) = stderr {
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    warn!(target: "sing_box", "{line}");
                }
            });
        }

        Ok(child)
    }

    fn map_exit_status(status: std::io::Result<std::process::ExitStatus>) -> Result<()> {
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

    async fn terminate_child(child: &mut Child) {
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

fn make_interval(duration: Option<Duration>) -> Option<Interval> {
    duration.map(|d| {
        let mut interval = tokio::time::interval_at(Instant::now() + d, d);
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        interval
    })
}

async fn sleep_until_opt(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    } else {
        std::future::pending::<()>().await;
    }
}

async fn next_tick(timer: Option<&mut Interval>) {
    if let Some(interval) = timer {
        interval.tick().await;
    } else {
        std::future::pending::<()>().await;
    }
}

async fn recv_command(cmd_rx: Option<&mut mpsc::Receiver<GatewayCommand>>) -> GatewayCommand {
    if let Some(rx) = cmd_rx
        && let Some(cmd) = rx.recv().await
    {
        return cmd;
    }
    std::future::pending::<GatewayCommand>().await
}

impl crate::config::validator::ConfigValidator for ProcessSupervisor {
    fn validate_config(&self, path: &Path) -> Result<()> {
        self.check_config(Some(path))
    }
}
