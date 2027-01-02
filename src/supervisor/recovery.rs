use std::future::Future;
use std::time::Duration;
use tokio::select;
use tokio::sync::watch;
use tokio::time::Instant;
use tracing::{info, warn};

use crate::config::{
    GatewayConfig, Ipv6Policy, RuntimeConfigEngine, extract_runtime_network_hints,
    load_gateway_config, save_gateway_config,
};
use crate::control::{
    GatewayActionResponse, GatewayLifecycleState, InitialSingBoxStatusConfig, LifecycleOpGuard,
    RecoveryMode, RecoveryTrigger,
};
use crate::error::{CantoError, Result};
use crate::network::{NetworkGuard, resolve_cn_ip_urls, resolve_cn_ipv6_urls};
use crate::singbox::{
    GitHubReleaseClient, bootstrap_if_missing, probe_version_label, resolve_binary_paths,
};
use crate::supervisor::gateway_apply::{build_cn_ip_config, wait_health_window};
use crate::supervisor::gateway_loop::{GatewayRuntime, RunningState, RuntimePhase};
use crate::supervisor::network_watch::{NetworkWatcherState, publish_network_capture_state};
use crate::supervisor::process::ProcessSupervisor;
use crate::time::now_unix_secs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BootAction {
    StartImmediately,
    StartupDelay,
    StayStandby,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AutoAttemptSource {
    BootInitial,
    StartupDelay,
    BackoffRetry,
}

pub(super) enum StartAttemptOutcome {
    Started(Box<RunningState>),
    Shutdown,
}

async fn wait_or_shutdown<F, T>(
    fut: F,
    #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
) -> Option<T>
where
    F: Future<Output = T>,
{
    #[cfg(unix)]
    {
        select! {
            out = fut => Some(out),
            _ = tokio::signal::ctrl_c() => None,
            _ = sigterm.recv() => None,
        }
    }
    #[cfg(not(unix))]
    {
        select! {
            out = fut => Some(out),
            _ = tokio::signal::ctrl_c() => None,
        }
    }
}

impl GatewayRuntime {
    pub(super) fn enter_uninitialized_state(&mut self) {
        self.active_config = None;
        self.publish_standby_observability(None);
        self.handle.cancel_recovery();
        self.handle.set_sing_box_pid(None);
        self.handle
            .set_lifecycle_state(GatewayLifecycleState::Uninitialized, None, false);
    }

    pub(super) fn cancel_and_enter_error_state(&mut self, reason: String) {
        self.handle.cancel_recovery();
        self.enter_error_state(reason);
    }

    pub(super) fn enter_error_for_mode(&self, reason: String, trigger: RecoveryTrigger) {
        if self.opts.web_gateway_mode {
            self.enter_recoverable_error(reason, trigger, false);
        } else {
            self.enter_error_state(reason);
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
        self.publish_standby_observability(self.active_config.as_ref());
        self.handle
            .set_lifecycle_state(GatewayLifecycleState::Error, Some(reason), false);
    }

    pub(super) fn enter_recoverable_error(
        &self,
        reason: String,
        trigger: RecoveryTrigger,
        record_attempt: bool,
    ) {
        self.enter_error_state(reason);
        let (attempt, delay) = self.handle.schedule_recovery_backoff(
            trigger,
            record_attempt,
            Instant::now(),
            now_unix_secs(),
        );
        warn!(
            "Gateway entered Error + backoff_retry (trigger={}, attempt={}, next_delay={:?})",
            trigger.as_str(),
            attempt,
            delay
        );
    }

    pub(super) async fn execute_automatic_start_attempt(
        &mut self,
        source: AutoAttemptSource,
        #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
    ) -> RuntimePhase {
        let attempt_trigger = match source {
            AutoAttemptSource::StartupDelay => Some(RecoveryTrigger::StartupDelay),
            AutoAttemptSource::BootInitial | AutoAttemptSource::BackoffRetry => None,
        };
        let Some(_auto_guard) = self.handle.begin_auto_recovery_attempt(attempt_trigger) else {
            return RuntimePhase::Standby;
        };

        // Re-read and validate work_dir/gateway.json before every automatic attempt.
        let cfg = match load_gateway_config(&self.opts.work_dir) {
            Ok(Some(c)) => c,
            Ok(None) => {
                let err = CantoError::Config(format!(
                    "Gateway config '{}' not found; stopping automatic recovery",
                    crate::config::gateway_config_path(&self.opts.work_dir).display()
                ));
                if !self.opts.web_gateway_mode {
                    return RuntimePhase::Shutdown(Err(err));
                }
                warn!("{err}");
                self.enter_uninitialized_state();
                return RuntimePhase::Standby;
            }
            Err(err) => {
                if !self.opts.web_gateway_mode {
                    return RuntimePhase::Shutdown(Err(err));
                }
                warn!("Gateway config became invalid; stopping automatic recovery: {err}");
                self.active_config = None;
                self.cancel_and_enter_error_state(err.to_string());
                return RuntimePhase::Standby;
            }
        };

        if !cfg.enabled {
            if !self.opts.web_gateway_mode {
                return RuntimePhase::Shutdown(Err(CantoError::Config(
                    "gateway.json has enabled=false; set enabled=true or enable [web].gateway"
                        .to_string(),
                )));
            }
            info!("gateway.json now has enabled=false; cancelling automatic recovery");
            self.active_config = Some(cfg.clone());
            self.publish_standby_observability(Some(&cfg));
            self.handle.cancel_recovery();
            self.handle.set_sing_box_pid(None);
            self.handle
                .set_lifecycle_state(GatewayLifecycleState::Stopped, None, false);
            return RuntimePhase::Standby;
        }

        if let Err(err) = cfg.validate_for_start() {
            if !self.opts.web_gateway_mode {
                return RuntimePhase::Shutdown(Err(err));
            }
            warn!("gateway.json failed validate_for_start(); stopping automatic recovery: {err}");
            self.active_config = Some(cfg.clone());
            self.cancel_and_enter_error_state(err.to_string());
            return RuntimePhase::Standby;
        }

        self.active_config = Some(cfg.clone());
        self.handle
            .set_recovery_startup_delay_secs(cfg.startup_delay_secs);

        match self
            .start_from_config_cancellable(
                cfg,
                #[cfg(unix)]
                sigterm,
            )
            .await
        {
            Ok(StartAttemptOutcome::Shutdown) => RuntimePhase::Shutdown(Ok(())),
            Ok(StartAttemptOutcome::Started(running)) => {
                // Zero flash writes during automatic recovery (enabled=true is already persisted).
                self.active_config = Some(running.config.clone());
                self.handle.on_recovery_entered_running(Instant::now());
                RuntimePhase::Running(running)
            }
            Err(err) => {
                if !self.opts.web_gateway_mode {
                    return RuntimePhase::Shutdown(Err(err));
                }
                let trigger = match source {
                    AutoAttemptSource::BootInitial | AutoAttemptSource::StartupDelay => {
                        RecoveryTrigger::BootFailure
                    }
                    AutoAttemptSource::BackoffRetry => self
                        .handle
                        .recovery_last_trigger()
                        .unwrap_or(RecoveryTrigger::RuntimeFailure),
                };
                warn!("Automatic gateway start failed; scheduling backoff retry: {err}");
                self.enter_recoverable_error(err.to_string(), trigger, false);
                RuntimePhase::Standby
            }
        }
    }

    pub(super) async fn start_from_config_cancellable(
        &self,
        config: GatewayConfig,
        #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
    ) -> Result<StartAttemptOutcome> {
        config.validate_for_start()?;
        let apply_network = config.network.should_apply_capture(self.opts.no_network)?;
        let binary_paths = resolve_binary_paths(&config.singbox.binary, &self.opts.work_dir);

        if config.singbox.update.auto_download {
            let gh_client =
                GitHubReleaseClient::new(config.singbox.update.api_base_url.as_deref())?;
            let update_cfg = config.singbox.update.clone();
            let Some(boot_res) = wait_or_shutdown(
                bootstrap_if_missing(&binary_paths, &update_cfg, &self.opts.work_dir, &gh_client),
                #[cfg(unix)]
                sigterm,
            )
            .await
            else {
                return Ok(StartAttemptOutcome::Shutdown);
            };
            if let Some(boot) = boot_res? {
                info!(
                    "Bootstrapped sing-box binary {} at {}",
                    boot.current_version,
                    boot.binary_path.display()
                );
            }
        }

        let binary_paths_probe = binary_paths.clone();
        let config_path_probe = config.singbox.config_path.clone();
        let work_dir_probe = self.opts.work_dir.clone();
        let log_buf_probe = self.handle.log_buffer();
        let Some(probe_res) = wait_or_shutdown(
            tokio::task::spawn_blocking(move || {
                let sup = ProcessSupervisor::new(
                    binary_paths_probe.configured().to_path_buf(),
                    config_path_probe,
                    work_dir_probe,
                )
                .with_log_buffer(log_buf_probe);
                sup.verify_binary()
            }),
            #[cfg(unix)]
            sigterm,
        )
        .await
        else {
            return Ok(StartAttemptOutcome::Shutdown);
        };
        let probe = probe_res
            .map_err(|e| CantoError::Process(format!("binary probe task panicked: {e}")))??;
        let supervisor = ProcessSupervisor::new(
            config.singbox.binary.clone(),
            config.singbox.config_path.clone(),
            self.opts.work_dir.clone(),
        )
        .with_health_window(self.opts.binary_switch_health_window)
        .with_log_buffer(self.handle.log_buffer());
        let installed_ver = Some(probe_version_label(&probe));

        let config_engine = RuntimeConfigEngine::from_gateway_config(&self.opts.work_dir, &config)?;
        let Some(initial_report_res) = wait_or_shutdown(
            config_engine.prepare_initial_detailed(),
            #[cfg(unix)]
            sigterm,
        )
        .await
        else {
            return Ok(StartAttemptOutcome::Shutdown);
        };
        let initial_report = initial_report_res?;
        let initial_hints = extract_runtime_network_hints(&initial_report.overlayed);

        let network_guard = if apply_network {
            let Some(guard_res) = wait_or_shutdown(
                NetworkGuard::start_with_web_port(
                    config.network.clone(),
                    &self.opts.work_dir,
                    initial_hints,
                    self.opts.web_port,
                    &self.cnip_fetcher,
                ),
                #[cfg(unix)]
                sigterm,
            )
            .await
            else {
                let _ = NetworkGuard::teardown_manual(&config.network);
                return Ok(StartAttemptOutcome::Shutdown);
            };
            Some(guard_res?)
        } else {
            info!("Network rules disabled (pure proxy mode)");
            None
        };

        let cnip_enabled = apply_network && config.network.bypass_cn;
        let cnip_v6_enabled = cnip_enabled && config.network.ipv6 != Ipv6Policy::Passthrough;
        let resolved_cn_ip_urls = if cnip_enabled {
            resolve_cn_ip_urls(&config.network.cn_ip_urls)?
        } else {
            config.network.cn_ip_urls.clone()
        };
        let resolved_cn_ipv6_urls = if cnip_v6_enabled {
            resolve_cn_ipv6_urls(&config.network.cn_ipv6_urls)?
        } else {
            config.network.cn_ipv6_urls.clone()
        };
        let source_interval = (config_engine.is_url_source()
            && config.singbox.refresh_interval_secs > 0)
            .then(|| Duration::from_secs(config.singbox.refresh_interval_secs));
        let cnip_interval = (cnip_enabled && config.network.cn_ip_refresh_interval_secs > 0)
            .then(|| Duration::from_secs(config.network.cn_ip_refresh_interval_secs));
        let cn_ip_cfg = build_cn_ip_config(
            cnip_enabled,
            cnip_v6_enabled,
            apply_network,
            self.opts.no_network,
            resolved_cn_ip_urls.clone(),
            resolved_cn_ipv6_urls.clone(),
            network_guard.as_ref().and_then(NetworkGuard::initial_cnip),
            network_guard
                .as_ref()
                .and_then(NetworkGuard::initial_cnip_ipv6),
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
        publish_network_capture_state(
            &self.handle,
            apply_network,
            network_guard.as_ref(),
            self.opts.no_network,
        );

        let Some(health_res) = wait_or_shutdown(
            wait_health_window(&mut child, self.opts.start_health_window),
            #[cfg(unix)]
            sigterm,
        )
        .await
        else {
            ProcessSupervisor::terminate_child(&mut child).await;
            drop(network_guard);
            self.handle.set_sing_box_pid(None);
            return Ok(StartAttemptOutcome::Shutdown);
        };

        if let Err(err) = health_res {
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

        let network_watcher = NetworkWatcherState::start(apply_network, &self.handle);
        let (staging_shutdown_tx, staging_shutdown_rx) = watch::channel(false);
        Ok(StartAttemptOutcome::Started(Box::new(RunningState {
            config,
            supervisor,
            binary_paths,
            config_engine,
            network_guard,
            network_watcher,
            apply_network,
            cnip_enabled,
            cnip_v6_enabled,
            resolved_cn_ip_urls,
            resolved_cn_ipv6_urls,
            child,
            pending_refresh_reply: None,
            active_staging_task: None,
            staging_shutdown_tx,
            staging_shutdown_rx,
        })))
    }

    pub(super) async fn handle_stop_gateway_standby(
        &mut self,
        guard: LifecycleOpGuard,
    ) -> RuntimePhase {
        match load_gateway_config(&self.opts.work_dir) {
            Ok(Some(mut cfg)) => {
                cfg.enabled = false;
                if let Err(err) = save_gateway_config(&self.opts.work_dir, &cfg) {
                    guard.complete(Err(err));
                    return RuntimePhase::Standby;
                }
                self.active_config = Some(cfg.clone());
                self.publish_standby_observability(Some(&cfg));
                let cancelled = self.handle.cancel_recovery();
                self.handle
                    .set_lifecycle_state(GatewayLifecycleState::Stopped, None, false);
                let msg = if cancelled {
                    "Gateway stopped (cancelled automatic recovery)".to_string()
                } else {
                    "Gateway is already stopped".to_string()
                };
                guard.complete(Ok(self.action_response(msg, false, false, None)));
            }
            Ok(None) => {
                let was_active = self.handle.recovery_mode() != RecoveryMode::Idle;
                self.enter_uninitialized_state();
                let msg = if was_active {
                    "Gateway config missing; cancelled automatic recovery".to_string()
                } else {
                    "Gateway is not initialized".to_string()
                };
                guard.complete(Ok(self.action_response(msg, false, false, None)));
            }
            Err(err) => {
                self.active_config = None;
                self.cancel_and_enter_error_state(err.to_string());
                guard.complete(Err(err));
            }
        }
        RuntimePhase::Standby
    }

    pub(super) async fn handle_start_gateway(
        &mut self,
        guard: LifecycleOpGuard,
        #[cfg(unix)] sigterm: &mut tokio::signal::unix::Signal,
    ) -> RuntimePhase {
        let cfg = match load_gateway_config(&self.opts.work_dir) {
            Ok(Some(c)) => c,
            Ok(None) => {
                self.enter_uninitialized_state();
                guard.complete(Err(CantoError::Config(
                    "gateway.json not found; save gateway configuration before starting"
                        .to_string(),
                )));
                return RuntimePhase::Standby;
            }
            Err(err) => {
                self.active_config = None;
                self.cancel_and_enter_error_state(err.to_string());
                guard.complete(Err(err));
                return RuntimePhase::Standby;
            }
        };

        let was_enabled = cfg.enabled;
        let prev_mode = self.handle.recovery_mode();
        let prev_trigger = self.handle.recovery_last_trigger();

        if let Err(err) = cfg.validate_for_start() {
            self.active_config = Some(cfg);
            self.cancel_and_enter_error_state(err.to_string());
            guard.complete(Err(err));
            return RuntimePhase::Standby;
        }

        // Manual StartGateway bypasses startup_delay_secs and preempts any countdown.
        match self
            .start_from_config_cancellable(
                cfg.clone(),
                #[cfg(unix)]
                sigterm,
            )
            .await
        {
            Ok(StartAttemptOutcome::Shutdown) => RuntimePhase::Shutdown(Ok(())),
            Ok(StartAttemptOutcome::Started(mut running)) => {
                if !running.config.enabled {
                    running.config.enabled = true;
                    if let Err(err) = save_gateway_config(&self.opts.work_dir, &running.config) {
                        ProcessSupervisor::terminate_child(&mut running.child).await;
                        drop(running.network_guard);
                        self.handle.cancel_recovery();
                        self.enter_error_state(err.to_string());
                        guard.complete(Err(err));
                        return RuntimePhase::Standby;
                    }
                }
                self.active_config = Some(running.config.clone());
                self.handle
                    .set_recovery_startup_delay_secs(running.config.startup_delay_secs);
                self.handle.on_recovery_entered_running(Instant::now());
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
                RuntimePhase::Running(running)
            }
            Err(err) => {
                self.active_config = Some(cfg);
                if self.opts.web_gateway_mode && was_enabled {
                    let trigger = match prev_mode {
                        RecoveryMode::StartupDelay => RecoveryTrigger::BootFailure,
                        RecoveryMode::BackoffRetry => {
                            prev_trigger.unwrap_or(RecoveryTrigger::RuntimeFailure)
                        }
                        RecoveryMode::Idle => RecoveryTrigger::RuntimeFailure,
                    };
                    self.enter_recoverable_error(err.to_string(), trigger, true);
                } else {
                    self.handle.cancel_recovery();
                    self.enter_error_state(err.to_string());
                }
                guard.complete(Err(err));
                RuntimePhase::Standby
            }
        }
    }
}
