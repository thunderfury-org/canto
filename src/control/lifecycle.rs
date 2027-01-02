use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use crate::config::{GatewayConfig, SingBoxUpdateSettings, SourceLocator, StartupLoadSource};
use crate::control::protocol::{ConfigChangeTier, GatewayActionResponse, GatewayLifecycleState};
use crate::control::schedule::RefreshSchedule;
use crate::control::singbox::InitialSingBoxStatusConfig;
use crate::control::state::{
    ControlInner, GatewayCommand, GatewayControlHandle, InitialCnIpStatusConfig,
    InitialStatusConfig, StandbyInstallOverrides, lock_unpoisoned,
};
use crate::error::{CantoError, Result};
use crate::singbox::{SingBoxBinaryPaths, resolve_display_target};
use crate::time::{format_unix_utc, now_unix_secs};

/// Guards an exclusive lifecycle operation (`start`, `stop`, `restart`, `apply_config`,
/// or standby `install_sing_box`). Ensures the slot clears and waiters wake on drop.
pub struct LifecycleOpGuard {
    generation: u64,
    inner: Arc<Mutex<ControlInner>>,
    tx: Option<oneshot::Sender<Result<GatewayActionResponse>>>,
    finished: bool,
}

impl LifecycleOpGuard {
    pub(crate) fn new(
        generation: u64,
        inner: Arc<Mutex<ControlInner>>,
        tx: oneshot::Sender<Result<GatewayActionResponse>>,
    ) -> Self {
        Self {
            generation,
            inner,
            tx: Some(tx),
            finished: false,
        }
    }

    pub fn complete(mut self, result: Result<GatewayActionResponse>) {
        self.clear_inflight();
        self.finished = true;
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(result);
        }
    }

    fn clear_inflight(&self) {
        lock_unpoisoned(&self.inner).release_lifecycle_slot(self.generation);
    }
}

impl Drop for LifecycleOpGuard {
    fn drop(&mut self) {
        self.clear_inflight();
        if !self.finished
            && let Some(tx) = self.tx.take()
        {
            let _ = tx.send(Err(CantoError::Process(
                "gateway lifecycle operation interrupted".to_string(),
            )));
        }
    }
}

/// Classifies the minimal impact tier when transitioning from `current` to `next`.
pub fn classify_config_change(current: &GatewayConfig, next: &GatewayConfig) -> ConfigChangeTier {
    let restart_required = current.singbox.binary != next.singbox.binary
        || current.singbox.source != next.singbox.source
        || current.singbox.config_path != next.singbox.config_path
        || current.singbox.hosts_enabled != next.singbox.hosts_enabled
        || current.singbox.hosts_paths != next.singbox.hosts_paths
        || current.singbox.clash_api_listen != next.singbox.clash_api_listen
        || current.network.tproxy_port != next.network.tproxy_port
        || current.network.dns_port != next.network.dns_port
        || current.network.mixed_port != next.network.mixed_port
        || current.network.routing_mark != next.network.routing_mark;
    if restart_required {
        return ConfigChangeTier::Tier2RestartRequired;
    }

    let network_only = current.network.enabled != next.network.enabled
        || current.network.ipv6 != next.network.ipv6
        || current.network.bypass_cn != next.network.bypass_cn
        || current.network.lan != next.network.lan
        || current.network.local != next.network.local
        || current.network.docker != next.network.docker
        || current.network.tcp != next.network.tcp
        || current.network.udp != next.network.udp
        || current.network.ports != next.network.ports
        || current.network.lan_cidrs != next.network.lan_cidrs
        || current.network.lan_ipv6_cidrs != next.network.lan_ipv6_cidrs
        || current.network.docker_cidrs != next.network.docker_cidrs
        || current.network.docker_ipv6_cidrs != next.network.docker_ipv6_cidrs
        || current.network.bypass_marks != next.network.bypass_marks
        || current.network.dns_bypass_gids != next.network.dns_bypass_gids
        || current.network.cn_ip_urls != next.network.cn_ip_urls
        || current.network.cn_ipv6_urls != next.network.cn_ipv6_urls
        || current.network.rule_priority != next.network.rule_priority
        || current.network.fwmark != next.network.fwmark;
    if network_only {
        return ConfigChangeTier::Tier1NetworkOnly;
    }

    ConfigChangeTier::Tier0Metadata
}

pub struct InitialLifecycleConfig {
    pub lifecycle: GatewayLifecycleState,
    pub last_error: Option<String>,
    pub network_capture_active: bool,
    pub clash_api_ui_url: Option<String>,
    pub status: InitialStatusConfig,
}

impl GatewayControlHandle {
    pub fn new_with_lifecycle(
        cfg: InitialLifecycleConfig,
    ) -> (Self, mpsc::Receiver<GatewayCommand>) {
        let (handle, rx) = Self::new(cfg.status);
        {
            let mut inner = lock_unpoisoned(&handle.inner);
            inner.snapshot.lifecycle = cfg.lifecycle;
            inner.snapshot.running = cfg.lifecycle == GatewayLifecycleState::Running;
            inner.snapshot.last_error = cfg.last_error;
            inner.snapshot.network_capture_active = cfg.network_capture_active;
            inner.snapshot.clash_api_ui_url = cfg.clash_api_ui_url;
            if cfg.lifecycle != GatewayLifecycleState::Running {
                inner.snapshot.source.last_applied_at = None;
            }
        }
        (handle, rx)
    }

    pub fn set_lifecycle_state(
        &self,
        lifecycle: GatewayLifecycleState,
        last_error: Option<String>,
        network_capture_active: bool,
    ) {
        let (changed, err_changed) = {
            let mut inner = lock_unpoisoned(&self.inner);
            let changed = inner.snapshot.lifecycle != lifecycle;
            let err_changed = inner.snapshot.last_error != last_error;
            inner.snapshot.lifecycle = lifecycle;
            inner.snapshot.running = lifecycle == GatewayLifecycleState::Running;
            inner.snapshot.last_error = last_error.clone();
            inner.snapshot.network_capture_active = network_capture_active;
            (changed, err_changed)
        };
        if changed || (err_changed && last_error.is_some()) {
            match last_error {
                Some(ref err) => self.log_event(
                    "error",
                    format!("gateway lifecycle -> {}: {err}", lifecycle.as_str()),
                ),
                None => self.log_event(
                    "info",
                    format!(
                        "gateway lifecycle -> {} (capture={network_capture_active})",
                        lifecycle.as_str()
                    ),
                ),
            }
        }
    }

    pub fn set_clash_api_ui_url(&self, url: Option<String>) {
        lock_unpoisoned(&self.inner).snapshot.clash_api_ui_url = url;
    }

    pub fn reconfigure_source_observability(
        &self,
        locator: &SourceLocator,
        interval: Option<Duration>,
        startup_source: StartupLoadSource,
        fallback_error: Option<String>,
        applied: bool,
    ) {
        let now_instant = Instant::now();
        let now_unix = now_unix_secs();
        let now_str = format_unix_utc(now_unix);
        let sched = RefreshSchedule::new(
            interval,
            startup_source == StartupLoadSource::CacheFallback,
            now_instant,
            now_unix,
        );
        let mut inner = lock_unpoisoned(&self.inner);
        inner.snapshot.source.locator = locator.to_string();
        inner.snapshot.source.kind = locator.kind();
        inner.snapshot.source.startup_source = startup_source;
        inner.snapshot.source.startup_fallback_error = fallback_error;
        inner.snapshot.source.refresh_interval_secs = interval.map(|d| d.as_secs()).unwrap_or(0);
        inner.snapshot.source.consecutive_failures = sched.consecutive_failures();
        inner.snapshot.source.schedule_mode = sched.mode();
        inner.snapshot.source.next_refresh_at = sched.next_refresh_rfc3339();
        if !applied {
            inner.snapshot.source.last_applied_at = None;
        } else if startup_source != StartupLoadSource::CacheFallback {
            inner.snapshot.source.last_applied_at = Some(now_str);
        }
        inner.source_schedule = sched;
    }

    pub fn update_source_schedule_interval(&self, interval: Option<Duration>) {
        let now_instant = Instant::now();
        let now_unix = now_unix_secs();
        let sched = RefreshSchedule::new(interval, false, now_instant, now_unix);
        let mut inner = lock_unpoisoned(&self.inner);
        inner.snapshot.source.refresh_interval_secs = interval.map(|d| d.as_secs()).unwrap_or(0);
        inner.snapshot.source.consecutive_failures = sched.consecutive_failures();
        inner.snapshot.source.schedule_mode = sched.mode();
        inner.snapshot.source.next_refresh_at = sched.next_refresh_rfc3339();
        inner.source_schedule = sched;
    }

    pub fn update_cn_ip_schedule_interval(&self, interval: Option<Duration>) {
        let now_instant = Instant::now();
        let now_unix = now_unix_secs();
        let mut inner = lock_unpoisoned(&self.inner);
        if !inner.snapshot.cn_ip.enabled {
            return;
        }
        let sched =
            RefreshSchedule::new_with_last_updated(interval, None, true, now_instant, now_unix);
        inner.snapshot.cn_ip.refresh_interval_secs = interval.map(|d| d.as_secs()).unwrap_or(0);
        inner.snapshot.cn_ip.consecutive_failures = sched.consecutive_failures();
        inner.snapshot.cn_ip.schedule_mode = sched.mode();
        inner.snapshot.cn_ip.next_refresh_at = sched.next_refresh_rfc3339();
        inner.cn_ip_schedule = sched;
    }

    pub fn reconfigure_cn_ip_observability(&self, cfg: InitialCnIpStatusConfig) {
        let now_instant = Instant::now();
        let now_unix = now_unix_secs();
        let mut inner = lock_unpoisoned(&self.inner);
        if cfg.enabled {
            let sched = RefreshSchedule::new_with_last_updated(
                cfg.interval,
                cfg.updated_at_unix,
                cfg.downloaded_on_startup,
                now_instant,
                now_unix,
            );
            inner.cn_ip_disabled_reason = None;
            inner.snapshot.cn_ip.enabled = true;
            inner.snapshot.cn_ip.cidr_count = cfg.cidr_count;
            inner.snapshot.cn_ip.configured_sources = cfg.configured_sources;
            inner.snapshot.cn_ip.active_source_url = cfg.active_source_url;
            inner.snapshot.cn_ip.refresh_interval_secs =
                cfg.interval.map(|d| d.as_secs()).unwrap_or(0);
            inner.snapshot.cn_ip.last_applied_at = cfg.updated_at_unix.map(format_unix_utc);
            inner.snapshot.cn_ip.last_reason = cfg.startup_note;
            inner.snapshot.cn_ip.consecutive_failures = sched.consecutive_failures();
            inner.snapshot.cn_ip.schedule_mode = sched.mode();
            inner.snapshot.cn_ip.next_refresh_at = sched.next_refresh_rfc3339();
            inner.snapshot.cn_ip.ipv6 = cfg.ipv6.into_snapshot();
            inner.cn_ip_schedule = sched;
        } else {
            let sched =
                RefreshSchedule::new_with_last_updated(None, None, false, now_instant, now_unix);
            let reason = cfg
                .disabled_reason
                .unwrap_or_else(|| "CN IP bypass is disabled".to_string());
            inner.cn_ip_disabled_reason = Some(reason.clone());
            inner.snapshot.cn_ip.enabled = false;
            inner.snapshot.cn_ip.cidr_count = 0;
            inner.snapshot.cn_ip.configured_sources = cfg.configured_sources;
            inner.snapshot.cn_ip.active_source_url = None;
            inner.snapshot.cn_ip.refresh_interval_secs = 0;
            inner.snapshot.cn_ip.last_reason = Some(reason);
            inner.snapshot.cn_ip.consecutive_failures = 0;
            inner.snapshot.cn_ip.schedule_mode = sched.mode();
            inner.snapshot.cn_ip.next_refresh_at = None;
            inner.snapshot.cn_ip.ipv6 = cfg.ipv6.into_snapshot();
            inner.cn_ip_schedule = sched;
        }
    }

    pub fn replace_sing_box_observability(&self, cfg: InitialSingBoxStatusConfig) {
        lock_unpoisoned(&self.inner).snapshot.sing_box = cfg.into_snapshot();
    }

    pub fn update_sing_box_policy(
        &self,
        update_cfg: &SingBoxUpdateSettings,
        paths: &SingBoxBinaryPaths,
    ) {
        let mut inner = lock_unpoisoned(&self.inner);
        let sb = &mut inner.snapshot.sing_box;
        sb.binary_path = paths.display_effective_binary();
        sb.managed = paths.is_using_managed();
        sb.version_spec = update_cfg.version.clone();
        sb.asset_target = resolve_display_target(update_cfg.target.as_deref());
        sb.keep_backup = update_cfg.keep_backup;
    }

    pub async fn start_gateway(&self) -> Result<GatewayActionResponse> {
        let (guard, rx) = self.begin_lifecycle_op("start gateway")?;
        self.dispatch_lifecycle(GatewayCommand::StartGateway { guard }, rx)
            .await
    }

    pub async fn stop_gateway(&self) -> Result<GatewayActionResponse> {
        let (guard, rx) = self.begin_lifecycle_op("stop gateway")?;
        self.dispatch_lifecycle(GatewayCommand::StopGateway { guard }, rx)
            .await
    }

    pub async fn restart_sing_box(&self) -> Result<GatewayActionResponse> {
        let (guard, rx) = self.begin_lifecycle_op("restart sing-box")?;
        self.dispatch_lifecycle(GatewayCommand::RestartSingBox { guard }, rx)
            .await
    }

    pub async fn apply_gateway_config(
        &self,
        config: GatewayConfig,
    ) -> Result<GatewayActionResponse> {
        let (guard, rx) = self.begin_lifecycle_op("apply gateway config")?;
        self.dispatch_lifecycle(
            GatewayCommand::ApplyGatewayConfig {
                config: Box::new(config),
                guard,
            },
            rx,
        )
        .await
    }

    pub async fn install_sing_box_standby(
        &self,
        version: Option<String>,
        force: bool,
        overrides: StandbyInstallOverrides,
    ) -> Result<GatewayActionResponse> {
        let (guard, rx) = self.begin_lifecycle_op("standby sing-box install")?;
        self.dispatch_lifecycle(
            GatewayCommand::InstallStandbySingBox {
                version,
                force,
                overrides,
                guard,
            },
            rx,
        )
        .await
    }

    fn begin_lifecycle_op(
        &self,
        label: &str,
    ) -> Result<(
        LifecycleOpGuard,
        oneshot::Receiver<Result<GatewayActionResponse>>,
    )> {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.any_inflight() {
            return Err(CantoError::Conflict(format!(
                "another gateway operation is already in progress; cannot start {label}"
            )));
        }
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        inner.lifecycle_inflight = Some(generation);
        let (tx, rx) = oneshot::channel();
        Ok((
            LifecycleOpGuard::new(generation, Arc::clone(&self.inner), tx),
            rx,
        ))
    }

    async fn dispatch_lifecycle(
        &self,
        cmd: GatewayCommand,
        rx: oneshot::Receiver<Result<GatewayActionResponse>>,
    ) -> Result<GatewayActionResponse> {
        if self.cmd_tx.send(cmd).await.is_err() {
            return Err(CantoError::Process(
                "gateway supervisor is shutting down".to_string(),
            ));
        }
        rx.await.map_err(|_| {
            CantoError::Process("gateway lifecycle channel closed unexpectedly".to_string())
        })?
    }
}
