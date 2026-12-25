use crate::config::validator::ConfigValidator;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::select;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{error, info, warn};

use crate::error::{CantoError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisorTick {
    SourceRefresh,
    CnIpRefresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickAction {
    Continue,
    RestartSingBox,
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
        let mut child = self.spawn_child().await?;
        Self::wait_for_exit_or_signal(&mut child).await
    }

    /// Supervises sing-box and restarts it when `on_refresh` returns true.
    ///
    /// Network rules are owned by the caller and must stay installed across
    /// restarts. A false return keeps the current child running.
    pub async fn run_supervised_with_refresh<F, Fut>(
        &self,
        interval: Duration,
        mut on_refresh: F,
    ) -> Result<()>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = bool>,
    {
        self.run_supervised_with_schedule(Some(interval), None, async |_tick| {
            if on_refresh().await {
                TickAction::RestartSingBox
            } else {
                TickAction::Continue
            }
        })
        .await
    }

    /// Supervises sing-box alongside optional independent source and CN IP refresh timers.
    pub async fn run_supervised_with_schedule<F>(
        &self,
        source_interval: Option<Duration>,
        cnip_interval: Option<Duration>,
        mut on_tick: F,
    ) -> Result<()>
    where
        F: AsyncFnMut(SupervisorTick) -> TickAction,
    {
        let mut source_timer = source_interval.map(|d| {
            let mut interval = tokio::time::interval_at(Instant::now() + d, d);
            interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
            interval
        });
        let mut cnip_timer = cnip_interval.map(|d| {
            let mut interval = tokio::time::interval_at(Instant::now() + d, d);
            interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
            interval
        });

        loop {
            let mut child = self.spawn_child().await?;
            loop {
                match Self::wait_for_event(&mut child, source_timer.as_mut(), cnip_timer.as_mut())
                    .await?
                {
                    Some(tick) => {
                        if on_tick(tick).await == TickAction::RestartSingBox {
                            info!("Source refresh applied; restarting sing-box");
                            Self::terminate_child(&mut child).await;
                            break;
                        }
                    }
                    None => return Ok(()),
                }
            }
        }
    }

    /// Returns `Some(tick)` when a timer fires, `None` on signal after
    /// the child was terminated. Child crash is returned as an error.
    async fn wait_for_event(
        child: &mut Child,
        source_timer: Option<&mut tokio::time::Interval>,
        cnip_timer: Option<&mut tokio::time::Interval>,
    ) -> Result<Option<SupervisorTick>> {
        let source_tick = async {
            if let Some(timer) = source_timer {
                timer.tick().await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        let cnip_tick = async {
            if let Some(timer) = cnip_timer {
                timer.tick().await;
            } else {
                std::future::pending::<()>().await;
            }
        };

        #[cfg(unix)]
        {
            let mut sigterm = tokio::signal::unix::signal(
                tokio::signal::unix::SignalKind::terminate(),
            )
            .map_err(|e| CantoError::Process(format!("Failed to listen for SIGTERM: {e}")))?;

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
                _ = source_tick => Ok(Some(SupervisorTick::SourceRefresh)),
                _ = cnip_tick => Ok(Some(SupervisorTick::CnIpRefresh)),
            }
        }

        #[cfg(not(unix))]
        {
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
                _ = source_tick => Ok(Some(SupervisorTick::SourceRefresh)),
                _ = cnip_tick => Ok(Some(SupervisorTick::CnIpRefresh)),
            }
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

    async fn wait_for_exit_or_signal(child: &mut Child) -> Result<()> {
        #[cfg(unix)]
        {
            let mut sigterm = tokio::signal::unix::signal(
                tokio::signal::unix::SignalKind::terminate(),
            )
            .map_err(|e| CantoError::Process(format!("Failed to listen for SIGTERM: {e}")))?;

            select! {
                status = child.wait() => Self::map_exit_status(status),
                _ = tokio::signal::ctrl_c() => {
                    info!("Received SIGINT (Ctrl+C). Terminating sing-box gracefully...");
                    Self::terminate_child(child).await;
                    Ok(())
                }
                _ = sigterm.recv() => {
                    info!("Received SIGTERM. Terminating sing-box gracefully...");
                    Self::terminate_child(child).await;
                    Ok(())
                }
            }
        }

        #[cfg(not(unix))]
        {
            select! {
                status = child.wait() => Self::map_exit_status(status),
                _ = tokio::signal::ctrl_c() => {
                    info!("Received SIGINT (Ctrl+C). Terminating sing-box gracefully...");
                    Self::terminate_child(child).await;
                    Ok(())
                }
            }
        }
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
                if tokio::time::timeout(std::time::Duration::from_secs(5), child.wait())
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

impl crate::config::validator::ConfigValidator for ProcessSupervisor {
    fn validate_config(&self, path: &Path) -> Result<()> {
        self.check_config(Some(path))
    }
}
