use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Child;
use tokio::select;
use tokio::time::Instant;
use tracing::warn;

use crate::config::{
    GatewayConfig, Ipv6Policy, NetworkSettings, RuntimeConfigEngine, RuntimeNetworkHints,
    SourceLocator, StartupLoadSource, extract_runtime_network_hints, save_gateway_config,
};
use crate::control::{
    ConfigChangeTier, DualCnIpRefreshRequest, GatewayLifecycleState, InitialCnIpStatusConfig,
    InitialCnIpv6StatusConfig, InitialSingBoxStatusConfig, LifecycleOpGuard, RecoveryTrigger,
    RefreshTrigger, StandbyInstallOverrides, classify_config_change, execute_cn_ip_dual_refresh,
};
use crate::error::{CantoError, Result};
use crate::network::{
    NetworkGuard, NetworkReconfigureInput, resolve_cn_ip_urls, resolve_cn_ipv6_urls,
};
use crate::singbox::{
    GitHubReleaseClient, StandbyInstallRequest, install_standby, probe_binary_version,
    probe_version_label, resolve_binary_paths,
};
use crate::supervisor::gateway_loop::{
    GatewayRuntime, RunningState, RuntimePhase, cleanup_running_tasks,
};
use crate::supervisor::network_watch::sync_network_after_reconfigure;
use crate::supervisor::process::ProcessSupervisor;

impl GatewayRuntime {
    pub(super) async fn run_cn_ip_refresh(
        &self,
        state: &mut RunningState,
        trigger: RefreshTrigger,
        force: bool,
        guard: crate::control::CnIpInflightGuard,
    ) {
        let current_v4 = state
            .network_guard
            .as_ref()
            .map(|g| g.current_cnip().to_vec())
            .unwrap_or_default();
        let current_v6 = state
            .network_guard
            .as_ref()
            .map(|g| g.current_cnip_ipv6().to_vec())
            .unwrap_or_default();
        execute_cn_ip_dual_refresh(
            trigger,
            force,
            guard,
            DualCnIpRefreshRequest {
                work_dir: &self.opts.work_dir,
                configured_v4_urls: &state.resolved_cn_ip_urls,
                current_v4_cidrs: &current_v4,
                cn_ipv6_enabled: state.cnip_v6_enabled,
                configured_v6_urls: &state.resolved_cn_ipv6_urls,
                current_v6_cidrs: &current_v6,
            },
            &self.cnip_fetcher,
            &self.handle,
            |next_v4, next_v6| {
                if let Some(ref mut net_guard) = state.network_guard {
                    net_guard.refresh_cnip_dual(
                        next_v4.map(|s| s.to_vec()),
                        next_v6.map(|s| s.to_vec()),
                    )?;
                }
                Ok(())
            },
        )
        .await;
    }

    pub(super) fn publish_standby_observability(&self, config: Option<&GatewayConfig>) {
        let (locator, source_interval, cn_ip, sing_box, ui_url) =
            build_initial_status_parts(&self.opts.work_dir, config);
        self.handle.reconfigure_source_observability(
            &locator,
            source_interval,
            StartupLoadSource::File,
            None,
            false,
        );
        self.handle.reconfigure_cn_ip_observability(cn_ip);
        self.handle.replace_sing_box_observability(sing_box);
        self.handle
            .reset_network_standby(Some("gateway is not running".to_string()));
        self.handle.set_clash_api_ui_url(ui_url);
        self.handle
            .set_recovery_startup_delay_secs(config.map(|c| c.startup_delay_secs).unwrap_or(0));
    }

    pub(super) async fn handle_apply_config_standby(
        &mut self,
        mut next: GatewayConfig,
        guard: LifecycleOpGuard,
    ) {
        if let Err(err) = next.validate_structure() {
            guard.complete(Err(err));
            return;
        }
        next.enabled = false;

        let needs_stage = self.active_config.as_ref().is_none_or(|cur| {
            classify_config_change(cur, &next) == ConfigChangeTier::Tier2RestartRequired
        });
        if needs_stage && !next.singbox.source.trim().is_empty() {
            let paths = resolve_binary_paths(&next.singbox.binary, &self.opts.work_dir);
            if probe_binary_version(&paths.effective_binary()).is_ok() {
                match RuntimeConfigEngine::from_gateway_config(&self.opts.work_dir, &next) {
                    Ok(engine) => {
                        if let Err(err) = engine.stage_candidate().await {
                            guard.complete(Err(err));
                            return;
                        }
                    }
                    Err(err) => {
                        guard.complete(Err(err));
                        return;
                    }
                }
            }
        }

        if let Err(err) = save_gateway_config(&self.opts.work_dir, &next) {
            guard.complete(Err(err));
            return;
        }

        self.handle.cancel_recovery();
        self.publish_standby_observability(Some(&next));
        self.handle
            .set_lifecycle_state(GatewayLifecycleState::Stopped, None, false);
        self.handle
            .log_event("info", "gateway config saved in standby (stopped)");
        self.active_config = Some(next);
        guard.complete(Ok(self.action_response(
            "Gateway configuration saved (stopped)".to_string(),
            false,
            false,
            None,
        )));
    }

    pub(super) async fn handle_install_standby(
        &mut self,
        version: Option<String>,
        force: bool,
        overrides: StandbyInstallOverrides,
        guard: LifecycleOpGuard,
    ) {
        let mut sb_cfg = self
            .active_config
            .as_ref()
            .map(|c| c.singbox.clone())
            .unwrap_or_else(|| GatewayConfig::default_for_work_dir(&self.opts.work_dir).singbox);
        if let Some(binary) = overrides.binary
            && !binary.as_os_str().is_empty()
        {
            sb_cfg.binary = binary;
        }
        if let Some(mirrors) = overrides.download_mirrors {
            sb_cfg.update.download_mirrors = mirrors;
        }
        if let Some(api_base_url) = overrides.api_base_url {
            let trimmed = api_base_url.trim();
            sb_cfg.update.api_base_url = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        if let Some(target) = overrides.target {
            let trimmed = target.trim();
            sb_cfg.update.target = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        if let Err(err) = sb_cfg.update.validate() {
            guard.complete(Err(err));
            return;
        }
        let client = match GitHubReleaseClient::new(sb_cfg.update.api_base_url.as_deref()) {
            Ok(c) => c,
            Err(err) => {
                guard.complete(Err(err));
                return;
            }
        };
        let paths = resolve_binary_paths(&sb_cfg.binary, &self.opts.work_dir);
        match install_standby(StandbyInstallRequest {
            paths: &paths,
            update_cfg: &sb_cfg.update,
            work_dir: &self.opts.work_dir,
            config_path: &sb_cfg.config_path,
            version_override: version.as_deref(),
            force,
            client: &client,
        })
        .await
        {
            Ok(outcome) => {
                let sb_status = InitialSingBoxStatusConfig::from_local(
                    &paths,
                    &sb_cfg.update,
                    &self.opts.work_dir,
                    Some(outcome.current_version.clone()),
                );
                self.handle.replace_sing_box_observability(sb_status);
                let msg = if outcome.up_to_date {
                    format!(
                        "sing-box binary already up to date ({})",
                        outcome.current_version
                    )
                } else {
                    format!(
                        "sing-box binary installed ({}) at {}",
                        outcome.current_version,
                        outcome.binary_path.display()
                    )
                };
                self.handle.log_event("info", msg.clone());
                guard.complete(Ok(self.action_response(msg, false, false, None)));
            }
            Err(err) => guard.complete(Err(err)),
        }
    }

    pub(super) async fn handle_apply_config_running(
        &mut self,
        mut state: RunningState,
        mut next: GatewayConfig,
        guard: LifecycleOpGuard,
    ) -> RuntimePhase {
        next.enabled = true;
        if let Err(err) = next.validate_for_start() {
            guard.complete(Err(err));
            return RuntimePhase::Running(Box::new(state));
        }

        match classify_config_change(&state.config, &next) {
            ConfigChangeTier::Tier0Metadata => {
                if let Err(err) = save_gateway_config(&self.opts.work_dir, &next) {
                    guard.complete(Err(err));
                    return RuntimePhase::Running(Box::new(state));
                }
                let src_interval = (state.config_engine.is_url_source()
                    && next.singbox.refresh_interval_secs > 0)
                    .then(|| Duration::from_secs(next.singbox.refresh_interval_secs));
                let cn_interval = (state.cnip_enabled
                    && next.network.cn_ip_refresh_interval_secs > 0)
                    .then(|| Duration::from_secs(next.network.cn_ip_refresh_interval_secs));
                self.handle.update_source_schedule_interval(src_interval);
                self.handle.update_cn_ip_schedule_interval(cn_interval);
                self.handle
                    .update_sing_box_policy(&next.singbox.update, &state.binary_paths);
                self.handle
                    .set_clash_api_ui_url(next.clash_api_ui_url.clone());
                self.handle
                    .set_recovery_startup_delay_secs(next.startup_delay_secs);
                self.handle.log_event(
                    "info",
                    "gateway config applied (tier0 metadata updated without restart)",
                );
                state.config = next.clone();
                self.active_config = Some(next);
                guard.complete(Ok(self.action_response(
                    "Metadata and schedule updated without restart".to_string(),
                    false,
                    false,
                    Some(ConfigChangeTier::Tier0Metadata),
                )));
                RuntimePhase::Running(Box::new(state))
            }
            ConfigChangeTier::Tier1NetworkOnly => {
                self.apply_tier1_network(state, next, guard).await
            }
            ConfigChangeTier::Tier2RestartRequired => {
                self.apply_tier2_restart(state, next, guard).await
            }
        }
    }

    async fn apply_tier1_network(
        &mut self,
        mut state: RunningState,
        next: GatewayConfig,
        guard: LifecycleOpGuard,
    ) -> RuntimePhase {
        let next_apply_network = match next.network.should_apply_capture(self.opts.no_network) {
            Ok(v) => v,
            Err(err) => {
                guard.complete(Err(err));
                return RuntimePhase::Running(Box::new(state));
            }
        };
        let next_cnip_enabled = next_apply_network && next.network.bypass_cn;
        let next_cnip_v6_enabled =
            next_cnip_enabled && next.network.ipv6 != Ipv6Policy::Passthrough;
        let next_urls = if next_cnip_enabled {
            match resolve_cn_ip_urls(&next.network.cn_ip_urls) {
                Ok(u) => u,
                Err(err) => {
                    guard.complete(Err(err));
                    return RuntimePhase::Running(Box::new(state));
                }
            }
        } else {
            next.network.cn_ip_urls.clone()
        };
        let next_v6_urls = if next_cnip_v6_enabled {
            match resolve_cn_ipv6_urls(&next.network.cn_ipv6_urls) {
                Ok(u) => u,
                Err(err) => {
                    guard.complete(Err(err));
                    return RuntimePhase::Running(Box::new(state));
                }
            }
        } else {
            next.network.cn_ipv6_urls.clone()
        };
        let prev_network = state.config.network.clone();
        let prev_apply_network = state.apply_network;
        let current_hints = current_runtime_hints(&state);
        let updated_nft = prev_apply_network || next_apply_network;

        if let Err(err) = self
            .reconcile_network_for_config(
                &mut state.network_guard,
                &next.network,
                next_apply_network,
                current_hints.clone(),
            )
            .await
        {
            state
                .network_watcher
                .suppress_after_mutation(Instant::now());
            guard.complete(Err(err));
            return RuntimePhase::Running(Box::new(state));
        }

        if let Err(err) = save_gateway_config(&self.opts.work_dir, &next) {
            if let Err(rollback_err) = self
                .reconcile_network_for_config(
                    &mut state.network_guard,
                    &prev_network,
                    prev_apply_network,
                    current_hints,
                )
                .await
            {
                warn!(
                    "Tier-1 rollback of network rules failed after config save error: {rollback_err}"
                );
            }
            sync_network_after_reconfigure(&mut state, self.opts.no_network, &self.handle);
            guard.complete(Err(err));
            return RuntimePhase::Running(Box::new(state));
        }

        if let Ok(engine) = RuntimeConfigEngine::from_gateway_config(&self.opts.work_dir, &next) {
            state.config_engine = engine;
        }
        let prev_snap_cnip = self.handle.snapshot().cn_ip;
        let prev_active_cnip_url = prev_snap_cnip.active_source_url;
        let prev_active_cnip_v6_url = prev_snap_cnip.ipv6.active_source_url;
        let urls_unchanged = state.config.network.cn_ip_urls == next.network.cn_ip_urls;
        let v6_urls_unchanged = state.config.network.cn_ipv6_urls == next.network.cn_ipv6_urls;
        state.apply_network = next_apply_network;
        state.cnip_enabled = next_cnip_enabled;
        state.cnip_v6_enabled = next_cnip_v6_enabled;
        state.resolved_cn_ip_urls = next_urls.clone();
        state.resolved_cn_ipv6_urls = next_v6_urls.clone();
        let src_interval = (state.config_engine.is_url_source()
            && next.singbox.refresh_interval_secs > 0)
            .then(|| Duration::from_secs(next.singbox.refresh_interval_secs));
        self.handle.update_source_schedule_interval(src_interval);
        self.handle
            .update_sing_box_policy(&next.singbox.update, &state.binary_paths);
        let cn_interval = (next_cnip_enabled && next.network.cn_ip_refresh_interval_secs > 0)
            .then(|| Duration::from_secs(next.network.cn_ip_refresh_interval_secs));
        let mut cn_cfg = build_cn_ip_config(
            next_cnip_enabled,
            next_cnip_v6_enabled,
            next_apply_network,
            self.opts.no_network,
            next_urls,
            next_v6_urls,
            state
                .network_guard
                .as_ref()
                .and_then(NetworkGuard::initial_cnip),
            state
                .network_guard
                .as_ref()
                .and_then(NetworkGuard::initial_cnip_ipv6),
            cn_interval,
        );
        if urls_unchanged && cn_cfg.enabled && cn_cfg.active_source_url.is_none() {
            cn_cfg.active_source_url = prev_active_cnip_url;
        }
        if v6_urls_unchanged && cn_cfg.ipv6.enabled && cn_cfg.ipv6.active_source_url.is_none() {
            cn_cfg.ipv6.active_source_url = prev_active_cnip_v6_url;
        }
        self.handle.reconfigure_cn_ip_observability(cn_cfg);
        self.handle
            .set_clash_api_ui_url(next.clash_api_ui_url.clone());
        self.handle
            .set_recovery_startup_delay_secs(next.startup_delay_secs);
        self.handle
            .set_lifecycle_state(GatewayLifecycleState::Running, None, next_apply_network);
        sync_network_after_reconfigure(&mut state, self.opts.no_network, &self.handle);
        self.handle.log_event(
            "info",
            if updated_nft {
                "gateway config applied (tier1 network rules updated without restarting sing-box)"
            } else {
                "gateway config applied (tier1 network configuration saved, capture inactive)"
            },
        );
        state.config = next.clone();
        self.active_config = Some(next);
        guard.complete(Ok(self.action_response(
            if updated_nft {
                "Network rules updated without restarting sing-box".to_string()
            } else {
                "Network configuration saved (capture inactive)".to_string()
            },
            false,
            updated_nft,
            Some(ConfigChangeTier::Tier1NetworkOnly),
        )));
        RuntimePhase::Running(Box::new(state))
    }

    async fn apply_tier2_restart(
        &mut self,
        mut state: RunningState,
        next: GatewayConfig,
        guard: LifecycleOpGuard,
    ) -> RuntimePhase {
        let next_apply_network = match next.network.should_apply_capture(self.opts.no_network) {
            Ok(v) => v,
            Err(err) => {
                guard.complete(Err(err));
                return RuntimePhase::Running(Box::new(state));
            }
        };
        let next_cnip_enabled = next_apply_network && next.network.bypass_cn;
        let next_cnip_v6_enabled =
            next_cnip_enabled && next.network.ipv6 != Ipv6Policy::Passthrough;
        let next_urls = if next_cnip_enabled {
            match resolve_cn_ip_urls(&next.network.cn_ip_urls) {
                Ok(u) => u,
                Err(err) => {
                    guard.complete(Err(err));
                    return RuntimePhase::Running(Box::new(state));
                }
            }
        } else {
            next.network.cn_ip_urls.clone()
        };
        let next_v6_urls = if next_cnip_v6_enabled {
            match resolve_cn_ipv6_urls(&next.network.cn_ipv6_urls) {
                Ok(u) => u,
                Err(err) => {
                    guard.complete(Err(err));
                    return RuntimePhase::Running(Box::new(state));
                }
            }
        } else {
            next.network.cn_ipv6_urls.clone()
        };
        let next_engine = match RuntimeConfigEngine::from_gateway_config(&self.opts.work_dir, &next)
        {
            Ok(e) => e,
            Err(err) => {
                guard.complete(Err(err));
                return RuntimePhase::Running(Box::new(state));
            }
        };

        let candidate = match next_engine.stage_candidate().await {
            Ok(c) => c,
            Err(err) => {
                guard.complete(Err(err));
                return RuntimePhase::Running(Box::new(state));
            }
        };

        let prev_cfg = state.config.clone();
        let prev_apply_network = state.apply_network;
        let updated_nft = prev_apply_network || next_apply_network;
        let prev_runtime_path = prev_cfg.singbox.config_path.clone();
        let prev_runtime_bytes = fs::read(&prev_runtime_path).ok();
        let prev_hints = current_runtime_hints(&state);

        if let Err(err) =
            crate::config::write_runtime_config(&candidate.overlayed, &next.singbox.config_path)
        {
            guard.complete(Err(err));
            return RuntimePhase::Running(Box::new(state));
        }

        if let Err(err) = self
            .reconcile_network_for_config(
                &mut state.network_guard,
                &next.network,
                next_apply_network,
                candidate.hints.clone(),
            )
            .await
        {
            if let Err(restore_err) = restore_runtime_file(
                &prev_runtime_path,
                prev_runtime_bytes.as_deref(),
                &next.singbox.config_path,
            ) {
                warn!("Failed to restore runtime config after network error: {restore_err}");
            }
            state
                .network_watcher
                .suppress_after_mutation(Instant::now());
            guard.complete(Err(err));
            return RuntimePhase::Running(Box::new(state));
        }

        let next_supervisor = ProcessSupervisor::new(
            next.singbox.binary.clone(),
            next.singbox.config_path.clone(),
            self.opts.work_dir.clone(),
        )
        .with_health_window(self.opts.binary_switch_health_window)
        .with_log_buffer(self.handle.log_buffer());

        ProcessSupervisor::terminate_child(&mut state.child).await;
        self.handle.set_sing_box_pid(None);

        let start_result = match next_supervisor.spawn_child().await {
            Ok(mut next_child) => {
                match wait_health_window(&mut next_child, self.opts.start_health_window).await {
                    Ok(()) => Ok(next_child),
                    Err(err) => {
                        ProcessSupervisor::terminate_child(&mut next_child).await;
                        Err(err)
                    }
                }
            }
            Err(err) => Err(err),
        };

        let prev_snap_cnip = self.handle.snapshot().cn_ip;
        let prev_active_cnip_url = prev_snap_cnip.active_source_url;
        let prev_active_cnip_v6_url = prev_snap_cnip.ipv6.active_source_url;
        let urls_unchanged = prev_cfg.network.cn_ip_urls == next.network.cn_ip_urls;
        let v6_urls_unchanged = prev_cfg.network.cn_ipv6_urls == next.network.cn_ipv6_urls;

        let mut next_child = match start_result {
            Ok(child) => child,
            Err(apply_err) => {
                let rollback = Tier2RollbackSnapshot {
                    prev_cfg: &prev_cfg,
                    prev_apply_network,
                    prev_runtime_bytes: prev_runtime_bytes.as_deref(),
                    next_runtime_path: &next.singbox.config_path,
                    prev_hints,
                };
                return self.rollback_tier2(state, rollback, apply_err, guard).await;
            }
        };

        if let Err(save_err) = save_gateway_config(&self.opts.work_dir, &next) {
            warn!("Failed to persist gateway.json after Tier-2 restart ({save_err}); rolling back");
            ProcessSupervisor::terminate_child(&mut next_child).await;
            self.handle.set_sing_box_pid(None);
            let rollback = Tier2RollbackSnapshot {
                prev_cfg: &prev_cfg,
                prev_apply_network,
                prev_runtime_bytes: prev_runtime_bytes.as_deref(),
                next_runtime_path: &next.singbox.config_path,
                prev_hints,
            };
            return self.rollback_tier2(state, rollback, save_err, guard).await;
        }

        next_engine.commit_candidate_cache(&candidate);
        let next_paths = resolve_binary_paths(&next.singbox.binary, &self.opts.work_dir);
        let src_interval = (next_engine.is_url_source() && next.singbox.refresh_interval_secs > 0)
            .then(|| Duration::from_secs(next.singbox.refresh_interval_secs));
        let cn_interval = (next_cnip_enabled && next.network.cn_ip_refresh_interval_secs > 0)
            .then(|| Duration::from_secs(next.network.cn_ip_refresh_interval_secs));
        let installed_ver = probe_binary_version(&next_paths.effective_binary())
            .ok()
            .map(|p| probe_version_label(&p));

        self.handle.reconfigure_source_observability(
            next_engine.locator(),
            src_interval,
            if next_engine.is_url_source() {
                StartupLoadSource::Live
            } else {
                StartupLoadSource::File
            },
            None,
            true,
        );
        let mut cn_cfg = build_cn_ip_config(
            next_cnip_enabled,
            next_cnip_v6_enabled,
            next_apply_network,
            self.opts.no_network,
            next_urls.clone(),
            next_v6_urls.clone(),
            state
                .network_guard
                .as_ref()
                .and_then(NetworkGuard::initial_cnip),
            state
                .network_guard
                .as_ref()
                .and_then(NetworkGuard::initial_cnip_ipv6),
            cn_interval,
        );
        if urls_unchanged && cn_cfg.enabled && cn_cfg.active_source_url.is_none() {
            cn_cfg.active_source_url = prev_active_cnip_url;
        }
        if v6_urls_unchanged && cn_cfg.ipv6.enabled && cn_cfg.ipv6.active_source_url.is_none() {
            cn_cfg.ipv6.active_source_url = prev_active_cnip_v6_url;
        }
        self.handle.reconfigure_cn_ip_observability(cn_cfg);
        self.handle
            .replace_sing_box_observability(InitialSingBoxStatusConfig::from_local(
                &next_paths,
                &next.singbox.update,
                &self.opts.work_dir,
                installed_ver,
            ));
        self.handle
            .set_clash_api_ui_url(next.clash_api_ui_url.clone());
        self.handle
            .set_recovery_startup_delay_secs(next.startup_delay_secs);
        self.handle.on_recovery_entered_running(Instant::now());
        self.handle.set_sing_box_pid(next_child.id());
        self.handle
            .set_lifecycle_state(GatewayLifecycleState::Running, None, next_apply_network);
        self.handle
            .log_event("info", "gateway config applied (tier2 sing-box restarted)");

        state.child = next_child;
        state.supervisor = next_supervisor;
        state.binary_paths = next_paths;
        state.config_engine = next_engine;
        state.apply_network = next_apply_network;
        state.cnip_enabled = next_cnip_enabled;
        state.cnip_v6_enabled = next_cnip_v6_enabled;
        state.resolved_cn_ip_urls = next_urls;
        state.resolved_cn_ipv6_urls = next_v6_urls;
        state.config = next.clone();
        self.active_config = Some(next);
        sync_network_after_reconfigure(&mut state, self.opts.no_network, &self.handle);
        guard.complete(Ok(self.action_response(
            "Gateway configuration applied and sing-box restarted".to_string(),
            true,
            updated_nft,
            Some(ConfigChangeTier::Tier2RestartRequired),
        )));
        RuntimePhase::Running(Box::new(state))
    }

    async fn rollback_tier2(
        &mut self,
        mut state: RunningState,
        snapshot: Tier2RollbackSnapshot<'_>,
        apply_err: CantoError,
        guard: LifecycleOpGuard,
    ) -> RuntimePhase {
        warn!("Tier-2 config apply failed ({apply_err}); rolling back to previous config");
        self.handle.log_event(
            "warn",
            format!("tier2 config apply failed ({apply_err}); rolling back to previous config"),
        );
        if let Err(restore_err) = restore_runtime_file(
            &snapshot.prev_cfg.singbox.config_path,
            snapshot.prev_runtime_bytes,
            snapshot.next_runtime_path,
        ) {
            return self
                .fail_tier2_rollback(
                    state,
                    &apply_err,
                    format!("failed to restore runtime config file: {restore_err}"),
                    guard,
                )
                .await;
        }
        if let Err(net_err) = self
            .reconcile_network_for_config(
                &mut state.network_guard,
                &snapshot.prev_cfg.network,
                snapshot.prev_apply_network,
                snapshot.prev_hints,
            )
            .await
        {
            return self
                .fail_tier2_rollback(
                    state,
                    &apply_err,
                    format!("failed to restore network rules: {net_err}"),
                    guard,
                )
                .await;
        }
        let rollback_start = match state.supervisor.spawn_child().await {
            Ok(mut prev_child) => {
                match wait_health_window(&mut prev_child, self.opts.start_health_window).await {
                    Ok(()) => Ok(prev_child),
                    Err(err) => {
                        ProcessSupervisor::terminate_child(&mut prev_child).await;
                        Err(err)
                    }
                }
            }
            Err(err) => Err(err),
        };
        match rollback_start {
            Ok(prev_child) => {
                let pid = prev_child.id();
                state.child = prev_child;
                self.handle.set_sing_box_pid(pid);
                sync_network_after_reconfigure(&mut state, self.opts.no_network, &self.handle);
                self.handle.log_event(
                    "warn",
                    format!("tier2 config apply rolled back to previous config ({apply_err})"),
                );
                guard.complete(Err(CantoError::ConfigRolledBack(apply_err.to_string())));
                RuntimePhase::Running(Box::new(state))
            }
            Err(rollback_err) => {
                self.fail_tier2_rollback(state, &apply_err, rollback_err.to_string(), guard)
                    .await
            }
        }
    }

    async fn fail_tier2_rollback(
        &mut self,
        mut state: RunningState,
        apply_err: &CantoError,
        rollback_detail: String,
        guard: LifecycleOpGuard,
    ) -> RuntimePhase {
        cleanup_running_tasks(&mut state).await;
        drop(state.network_guard);
        let msg =
            format!("config apply failed ({apply_err}) and rollback failed ({rollback_detail})");
        self.enter_error_for_mode(msg.clone(), RecoveryTrigger::RuntimeFailure);
        guard.complete(Err(CantoError::Process(msg)));
        RuntimePhase::Standby
    }

    async fn reconcile_network_for_config(
        &self,
        guard_slot: &mut Option<NetworkGuard>,
        network: &NetworkSettings,
        apply_network: bool,
        hints: RuntimeNetworkHints,
    ) -> Result<()> {
        if apply_network {
            if let Some(net_guard) = guard_slot.as_mut() {
                net_guard
                    .reconfigure(
                        NetworkReconfigureInput {
                            settings: network.clone(),
                            work_dir: &self.opts.work_dir,
                            hints,
                            web_port: self.opts.web_port,
                        },
                        &self.cnip_fetcher,
                    )
                    .await?;
            } else {
                *guard_slot = Some(
                    NetworkGuard::start_with_web_port(
                        network.clone(),
                        &self.opts.work_dir,
                        hints,
                        self.opts.web_port,
                        &self.cnip_fetcher,
                    )
                    .await?,
                );
            }
        } else {
            *guard_slot = None;
        }
        Ok(())
    }
}

struct Tier2RollbackSnapshot<'a> {
    prev_cfg: &'a GatewayConfig,
    prev_apply_network: bool,
    prev_runtime_bytes: Option<&'a [u8]>,
    next_runtime_path: &'a Path,
    prev_hints: RuntimeNetworkHints,
}

fn current_runtime_hints(state: &RunningState) -> RuntimeNetworkHints {
    state
        .network_guard
        .as_ref()
        .map(|g| g.current_hints().clone())
        .or_else(|| {
            state
                .config_engine
                .read_current_runtime_json()
                .map(|v| extract_runtime_network_hints(&v))
        })
        .unwrap_or_default()
}

pub(super) async fn wait_health_window(child: &mut Child, window: Duration) -> Result<()> {
    if window.is_zero() {
        return Ok(());
    }
    select! {
        status = child.wait() => {
            match status {
                Ok(s) => Err(CantoError::Process(format!(
                    "sing-box exited during health window with code {}",
                    s.code().unwrap_or(-1)
                ))),
                Err(e) => Err(CantoError::Process(format!(
                    "failed waiting for sing-box during health window: {e}"
                ))),
            }
        }
        _ = tokio::time::sleep(window) => Ok(()),
    }
}

fn restore_runtime_file(
    prev_path: &Path,
    prev_bytes: Option<&[u8]>,
    next_path: &Path,
) -> Result<()> {
    if next_path != prev_path
        && let Err(err) = fs::remove_file(next_path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        return Err(err.into());
    }
    if let Some(bytes) = prev_bytes {
        let tmp = prev_path.with_extension("rollback.next");
        fs::write(&tmp, bytes)?;
        if let Err(err) = fs::rename(&tmp, prev_path) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
    } else if next_path == prev_path
        && let Err(err) = fs::remove_file(prev_path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        return Err(err.into());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_cn_ip_config(
    cnip_enabled: bool,
    cnip_v6_enabled: bool,
    apply_network: bool,
    no_network: bool,
    configured_sources: Vec<String>,
    configured_v6_sources: Vec<String>,
    loaded: Option<&crate::network::LoadedCnIp>,
    loaded_v6: Option<&crate::network::LoadedCnIp>,
    interval: Option<Duration>,
) -> InitialCnIpStatusConfig {
    let ipv6 = if cnip_v6_enabled {
        InitialCnIpv6StatusConfig {
            enabled: true,
            disabled_reason: None,
            configured_sources: configured_v6_sources,
            active_source_url: loaded_v6.and_then(|l| l.active_source_url.clone()),
            cidr_count: loaded_v6.map(|l| l.cidrs.len()).unwrap_or(0),
            updated_at_unix: loaded_v6.and_then(|l| l.updated_at_unix),
            startup_note: loaded_v6.and_then(|l| l.startup_note.clone()),
        }
    } else {
        let reason = if !apply_network {
            if no_network {
                "network capture disabled (--no-network)"
            } else {
                "network.enabled is false"
            }
        } else if !cnip_enabled {
            "network.bypass_cn is false"
        } else {
            "network.ipv6 is passthrough"
        };
        InitialCnIpv6StatusConfig::disabled(configured_v6_sources, reason)
    };
    if cnip_enabled {
        InitialCnIpStatusConfig {
            enabled: true,
            disabled_reason: None,
            configured_sources,
            active_source_url: loaded.and_then(|l| l.active_source_url.clone()),
            cidr_count: loaded.map(|l| l.cidrs.len()).unwrap_or(0),
            updated_at_unix: loaded.and_then(|l| l.updated_at_unix),
            downloaded_on_startup: loaded.is_some_and(|l| l.downloaded_on_startup),
            startup_note: loaded.and_then(|l| l.startup_note.clone()),
            interval,
            ipv6,
        }
    } else {
        let reason = if !apply_network {
            if no_network {
                "network capture disabled (--no-network)"
            } else {
                "network.enabled is false"
            }
        } else {
            "network.bypass_cn is false"
        };
        let mut cfg = InitialCnIpStatusConfig::disabled(configured_sources, reason);
        cfg.ipv6 = ipv6;
        cfg
    }
}

pub(super) fn build_initial_status_parts(
    work_dir: &Path,
    config: Option<&GatewayConfig>,
) -> (
    SourceLocator,
    Option<Duration>,
    InitialCnIpStatusConfig,
    InitialSingBoxStatusConfig,
    Option<String>,
) {
    let default_cfg = GatewayConfig::default_for_work_dir(work_dir);
    let cfg = config.unwrap_or(&default_cfg);
    let locator = SourceLocator::parse(&cfg.singbox.source)
        .unwrap_or_else(|_| SourceLocator::File(PathBuf::from("<unconfigured>")));
    let source_interval = (locator.is_url() && cfg.singbox.refresh_interval_secs > 0)
        .then(|| Duration::from_secs(cfg.singbox.refresh_interval_secs));
    let paths = resolve_binary_paths(&cfg.singbox.binary, work_dir);
    let installed_ver = probe_binary_version(&paths.effective_binary())
        .ok()
        .map(|p| probe_version_label(&p));
    let sing_box = InitialSingBoxStatusConfig::from_local(
        &paths,
        &cfg.singbox.update,
        work_dir,
        installed_ver,
    );
    let cn_ip =
        InitialCnIpStatusConfig::disabled(cfg.network.cn_ip_urls.clone(), "gateway is not running")
            .with_ipv6_sources(cfg.network.cn_ipv6_urls.clone());
    (
        locator,
        source_interval,
        cn_ip,
        sing_box,
        cfg.clash_api_ui_url.clone(),
    )
}
