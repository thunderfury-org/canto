use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::config::{
    ConfigValidator, GatewayConfig, RefreshStatus, RuntimeConfigEngine, RuntimeNetworkHints,
    SourceFetcher, SourceLocator, StartupLoadSource,
};
use crate::control::cnip::{CnIpv6RefreshOutcomeRecord, InitialCnIpv6StatusConfig};
use crate::control::lifecycle::LifecycleOpGuard;
use crate::control::logs::{LogRingBuffer, LogSource};
use crate::control::protocol::{
    CnIpObservabilitySnapshot, CnIpRefreshTriggerResponse, GatewayLifecycleState,
    GatewayStatusSnapshot, NetworkObservabilitySnapshot, NetworkRefreshTriggerResponse,
    RecoveryObservabilitySnapshot, RefreshTrigger, RefreshTriggerResponse,
    SourceObservabilitySnapshot,
};
use crate::control::recovery::{RecoveryPolicy, RecoverySchedule};
use crate::control::schedule::RefreshSchedule;
use crate::control::singbox::{
    InitialSingBoxStatusConfig, PendingSingBoxSwitch, SingBoxInflightGuard,
};
use crate::error::{CantoError, Result};
use crate::network::{matched_cn_ip_source_url, read_cn_ip_file, refresh_cn_ip};
use crate::time::{format_unix_utc, now_unix_secs};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ControlRefreshError {
    Process(String),
    Config(String),
}

impl ControlRefreshError {
    fn into_canto_error(self) -> CantoError {
        match self {
            Self::Process(msg) => CantoError::Process(msg),
            Self::Config(msg) => CantoError::Config(msg),
        }
    }
}

type RefreshReplyResult<R> = std::result::Result<R, ControlRefreshError>;
type RefreshReplyTx<R> = watch::Sender<Option<RefreshReplyResult<R>>>;
type RefreshReplyRx<R> = watch::Receiver<Option<RefreshReplyResult<R>>>;

pub type SourceInflightGuard = InflightGuard<RefreshTriggerResponse>;
pub type CnIpInflightGuard = InflightGuard<CnIpRefreshTriggerResponse>;
pub type NetworkInflightGuard = InflightGuard<NetworkRefreshTriggerResponse>;

#[derive(Debug, Clone, Default)]
pub struct StandbyInstallOverrides {
    pub binary: Option<PathBuf>,
    pub download_mirrors: Option<Vec<String>>,
    pub api_base_url: Option<String>,
    pub target: Option<String>,
}

pub enum GatewayCommand {
    StartGateway {
        guard: LifecycleOpGuard,
    },
    StopGateway {
        guard: LifecycleOpGuard,
    },
    RestartSingBox {
        guard: LifecycleOpGuard,
    },
    ApplyGatewayConfig {
        config: Box<GatewayConfig>,
        guard: LifecycleOpGuard,
    },
    InstallStandbySingBox {
        version: Option<String>,
        force: bool,
        overrides: StandbyInstallOverrides,
        guard: LifecycleOpGuard,
    },
    RefreshSource {
        force: bool,
        guard: SourceInflightGuard,
    },
    RefreshCnIp {
        force: bool,
        guard: CnIpInflightGuard,
    },
    RefreshNetwork {
        force: bool,
        guard: NetworkInflightGuard,
    },
    UpdateSingBox {
        version: Option<String>,
        force: bool,
        guard: SingBoxInflightGuard,
    },
    ApplyStagedSingBox(Box<PendingSingBoxSwitch>),
    RollbackSingBox {
        guard: SingBoxInflightGuard,
    },
}

#[derive(Debug, Clone)]
pub struct InflightEntry<R> {
    generation: u64,
    force: bool,
    tx: RefreshReplyTx<R>,
}

pub trait RefreshSlotResponse: Clone + Send + 'static {
    fn slot_mut(inner: &mut ControlInner) -> (&mut Option<InflightEntry<Self>>, &mut bool);
    fn slot_ref(inner: &ControlInner) -> Option<&InflightEntry<Self>>;
    fn into_command(force: bool, guard: InflightGuard<Self>) -> GatewayCommand;
}

impl RefreshSlotResponse for RefreshTriggerResponse {
    fn slot_mut(inner: &mut ControlInner) -> (&mut Option<InflightEntry<Self>>, &mut bool) {
        (
            &mut inner.source_inflight,
            &mut inner.snapshot.source.in_flight,
        )
    }

    fn slot_ref(inner: &ControlInner) -> Option<&InflightEntry<Self>> {
        inner.source_inflight.as_ref()
    }

    fn into_command(force: bool, guard: InflightGuard<Self>) -> GatewayCommand {
        GatewayCommand::RefreshSource { force, guard }
    }
}

impl RefreshSlotResponse for CnIpRefreshTriggerResponse {
    fn slot_mut(inner: &mut ControlInner) -> (&mut Option<InflightEntry<Self>>, &mut bool) {
        (
            &mut inner.cn_ip_inflight,
            &mut inner.snapshot.cn_ip.in_flight,
        )
    }

    fn slot_ref(inner: &ControlInner) -> Option<&InflightEntry<Self>> {
        inner.cn_ip_inflight.as_ref()
    }

    fn into_command(force: bool, guard: InflightGuard<Self>) -> GatewayCommand {
        GatewayCommand::RefreshCnIp { force, guard }
    }
}

impl RefreshSlotResponse for NetworkRefreshTriggerResponse {
    fn slot_mut(inner: &mut ControlInner) -> (&mut Option<InflightEntry<Self>>, &mut bool) {
        (
            &mut inner.network_inflight,
            &mut inner.snapshot.network.in_flight,
        )
    }

    fn slot_ref(inner: &ControlInner) -> Option<&InflightEntry<Self>> {
        inner.network_inflight.as_ref()
    }

    fn into_command(force: bool, guard: InflightGuard<Self>) -> GatewayCommand {
        GatewayCommand::RefreshNetwork { force, guard }
    }
}

pub struct ControlInner {
    pub(crate) source_schedule: RefreshSchedule,
    pub(crate) cn_ip_schedule: RefreshSchedule,
    pub(crate) recovery: RecoverySchedule,
    pub(crate) lifecycle_free_notify: Arc<tokio::sync::Notify>,
    pub(crate) cn_ip_disabled_reason: Option<String>,
    pub(crate) network_disabled_reason: Option<String>,
    pub(crate) snapshot: GatewayStatusSnapshot,
    pub(crate) source_inflight: Option<InflightEntry<RefreshTriggerResponse>>,
    pub(crate) cn_ip_inflight: Option<InflightEntry<CnIpRefreshTriggerResponse>>,
    pub(crate) network_inflight: Option<InflightEntry<NetworkRefreshTriggerResponse>>,
    pub(crate) sing_box_inflight: Option<u64>,
    pub(crate) lifecycle_inflight: Option<u64>,
}

impl ControlInner {
    pub(crate) fn any_inflight(&self) -> bool {
        self.lifecycle_inflight.is_some()
            || self.sing_box_inflight.is_some()
            || self.source_inflight.is_some()
            || self.cn_ip_inflight.is_some()
            || self.network_inflight.is_some()
    }

    pub(crate) fn release_lifecycle_slot(&mut self, generation: u64) {
        if self.lifecycle_inflight == Some(generation) {
            self.lifecycle_inflight = None;
            self.lifecycle_free_notify.notify_waiters();
        }
    }
}

/// Completes or aborts a single in-flight refresh operation, ensuring every
/// coalesced waiter is woken even if the supervisor exits or restarts fail.
pub struct InflightGuard<R: RefreshSlotResponse = RefreshTriggerResponse> {
    generation: u64,
    inner: Arc<Mutex<ControlInner>>,
    tx: RefreshReplyTx<R>,
    finished: bool,
}

impl<R: RefreshSlotResponse> InflightGuard<R> {
    pub fn complete(mut self, result: std::result::Result<R, CantoError>) {
        let payload = result.map_err(|err| match err {
            CantoError::Process(msg) => ControlRefreshError::Process(msg),
            other => ControlRefreshError::Config(other.to_string()),
        });
        self.clear_inflight();
        self.finished = true;
        let _ = self.tx.send(Some(payload));
    }

    fn clear_inflight(&self) {
        let mut inner = lock_unpoisoned(&self.inner);
        let (slot, in_flight) = R::slot_mut(&mut inner);
        if slot
            .as_ref()
            .is_some_and(|entry| entry.generation == self.generation)
        {
            *slot = None;
            *in_flight = false;
            inner.lifecycle_free_notify.notify_waiters();
        }
    }
}

impl<R: RefreshSlotResponse> Drop for InflightGuard<R> {
    fn drop(&mut self) {
        self.clear_inflight();
        if !self.finished {
            let _ = self.tx.send(Some(Err(ControlRefreshError::Process(
                "gateway refresh interrupted".to_string(),
            ))));
        }
    }
}

/// Carries an in-flight source refresh reply until after `sing-box` finishes restarting.
pub struct PendingRefreshReply {
    guard: SourceInflightGuard,
    status: RefreshStatus,
    message: String,
    source: String,
}

impl PendingRefreshReply {
    pub fn new(
        guard: SourceInflightGuard,
        status: RefreshStatus,
        message: String,
        source: String,
    ) -> Self {
        Self {
            guard,
            status,
            message,
            source,
        }
    }

    pub fn resolve(self, restarted_sing_box: bool, sing_box_pid: Option<u32>) {
        self.guard.complete(Ok(RefreshTriggerResponse {
            status: self.status,
            message: self.message,
            restarted_sing_box,
            sing_box_pid,
            source: self.source,
        }));
    }
}

#[derive(Debug, Clone)]
pub struct InitialCnIpStatusConfig {
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    pub configured_sources: Vec<String>,
    pub active_source_url: Option<String>,
    pub cidr_count: usize,
    pub updated_at_unix: Option<u64>,
    pub downloaded_on_startup: bool,
    pub startup_note: Option<String>,
    pub interval: Option<Duration>,
    pub ipv6: InitialCnIpv6StatusConfig,
}

impl InitialCnIpStatusConfig {
    pub fn disabled(configured_sources: Vec<String>, reason: impl Into<String>) -> Self {
        let reason_str = reason.into();
        Self {
            enabled: false,
            disabled_reason: Some(reason_str.clone()),
            configured_sources,
            active_source_url: None,
            cidr_count: 0,
            updated_at_unix: None,
            downloaded_on_startup: false,
            startup_note: None,
            interval: None,
            ipv6: InitialCnIpv6StatusConfig::disabled(Vec::new(), reason_str),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CnIpRefreshOutcomeRecord {
    pub status: RefreshStatus,
    pub reason: String,
    pub cidr_count: usize,
    pub active_source_url: Option<String>,
    pub update_active_source: bool,
    pub ipv6: Option<CnIpv6RefreshOutcomeRecord>,
}

/// Shared in-process control handle used by the supervisor, UDS server, and future
/// gateway management surfaces (#89/#90).
///
/// Owns observability snapshots and independent `source` / `cn_ip` schedules and
/// single-flight slots behind a single mutex to avoid nested locking.
#[derive(Clone)]
pub struct GatewayControlHandle {
    pub(crate) inner: Arc<Mutex<ControlInner>>,
    pub(crate) cmd_tx: mpsc::Sender<GatewayCommand>,
    pub(crate) next_generation: Arc<AtomicU64>,
    pub(crate) log_buffer: Arc<LogRingBuffer>,
}

pub struct InitialStatusConfig {
    pub locator: SourceLocator,
    pub startup_source: StartupLoadSource,
    pub startup_fallback_error: Option<String>,
    pub source_interval: Option<Duration>,
    pub cn_ip: InitialCnIpStatusConfig,
    pub sing_box: InitialSingBoxStatusConfig,
}

impl GatewayControlHandle {
    pub fn new(cfg: InitialStatusConfig) -> (Self, mpsc::Receiver<GatewayCommand>) {
        let (cmd_tx, cmd_rx) = mpsc::channel(16);
        let now_instant = Instant::now();
        let now_unix = now_unix_secs();
        let now = format_unix_utc(now_unix);
        let source_schedule = RefreshSchedule::new(
            cfg.source_interval,
            cfg.startup_source == StartupLoadSource::CacheFallback,
            now_instant,
            now_unix,
        );
        let (cn_ip_schedule, cn_ip_disabled_reason, cn_ip_snapshot) = if cfg.cn_ip.enabled {
            let sched = RefreshSchedule::new_with_last_updated(
                cfg.cn_ip.interval,
                cfg.cn_ip.updated_at_unix,
                cfg.cn_ip.downloaded_on_startup,
                now_instant,
                now_unix,
            );
            let snap = CnIpObservabilitySnapshot {
                enabled: true,
                cidr_count: cfg.cn_ip.cidr_count,
                configured_sources: cfg.cn_ip.configured_sources,
                active_source_url: cfg.cn_ip.active_source_url,
                refresh_interval_secs: cfg.cn_ip.interval.map(|d| d.as_secs()).unwrap_or(0),
                in_flight: false,
                last_attempt_at: None,
                last_trigger: None,
                last_success_at: None,
                last_applied_at: cfg.cn_ip.updated_at_unix.map(format_unix_utc),
                last_outcome: None,
                last_reason: cfg.cn_ip.startup_note,
                consecutive_failures: sched.consecutive_failures(),
                schedule_mode: sched.mode(),
                next_refresh_at: sched.next_refresh_rfc3339(),
                ipv6: cfg.cn_ip.ipv6.into_snapshot(),
            };
            (sched, None, snap)
        } else {
            let sched =
                RefreshSchedule::new_with_last_updated(None, None, false, now_instant, now_unix);
            let reason = cfg
                .cn_ip
                .disabled_reason
                .unwrap_or_else(|| "CN IP bypass is disabled".to_string());
            let snap = CnIpObservabilitySnapshot {
                enabled: false,
                cidr_count: 0,
                configured_sources: cfg.cn_ip.configured_sources,
                active_source_url: None,
                refresh_interval_secs: 0,
                in_flight: false,
                last_attempt_at: None,
                last_trigger: None,
                last_success_at: None,
                last_applied_at: None,
                last_outcome: None,
                last_reason: Some(reason.clone()),
                consecutive_failures: 0,
                schedule_mode: sched.mode(),
                next_refresh_at: None,
                ipv6: cfg.cn_ip.ipv6.into_snapshot(),
            };
            (sched, Some(reason), snap)
        };

        let snapshot = GatewayStatusSnapshot {
            running: true,
            lifecycle: GatewayLifecycleState::Running,
            last_error: None,
            network_capture_active: false,
            clash_api_ui_url: None,
            gateway_pid: std::process::id(),
            started_at: now.clone(),
            sing_box_pid: None,
            recovery: RecoveryObservabilitySnapshot::default(),
            network: NetworkObservabilitySnapshot::default(),
            source: SourceObservabilitySnapshot {
                locator: cfg.locator.to_string(),
                kind: cfg.locator.kind(),
                startup_source: cfg.startup_source,
                startup_fallback_error: cfg.startup_fallback_error,
                refresh_interval_secs: cfg.source_interval.map(|d| d.as_secs()).unwrap_or(0),
                in_flight: false,
                last_attempt_at: None,
                last_trigger: None,
                last_success_at: None,
                last_applied_at: Some(now),
                last_outcome: None,
                last_reason: None,
                consecutive_failures: source_schedule.consecutive_failures(),
                schedule_mode: source_schedule.mode(),
                next_refresh_at: source_schedule.next_refresh_rfc3339(),
            },
            cn_ip: cn_ip_snapshot,
            sing_box: cfg.sing_box.into_snapshot(),
        };
        let handle = Self {
            inner: Arc::new(Mutex::new(ControlInner {
                source_schedule,
                cn_ip_schedule,
                recovery: RecoverySchedule::new(RecoveryPolicy::default(), 0),
                lifecycle_free_notify: Arc::new(tokio::sync::Notify::new()),
                cn_ip_disabled_reason,
                network_disabled_reason: None,
                snapshot,
                source_inflight: None,
                cn_ip_inflight: None,
                network_inflight: None,
                sing_box_inflight: None,
                lifecycle_inflight: None,
            })),
            cmd_tx,
            next_generation: Arc::new(AtomicU64::new(1)),
            log_buffer: Arc::new(LogRingBuffer::default()),
        };
        (handle, cmd_rx)
    }

    pub fn log_buffer(&self) -> Arc<LogRingBuffer> {
        Arc::clone(&self.log_buffer)
    }

    pub fn log_event(&self, level: &str, message: impl Into<String>) {
        self.log_buffer.push(LogSource::Canto, level, message);
    }

    pub fn snapshot(&self) -> GatewayStatusSnapshot {
        lock_unpoisoned(&self.inner).snapshot.clone()
    }

    /// Returns the next automatic source refresh deadline, or `None` while a source
    /// refresh is already in flight so an expired timer never busy-loops.
    pub fn next_source_deadline(&self) -> Option<Instant> {
        let inner = lock_unpoisoned(&self.inner);
        if inner.source_inflight.is_some() {
            return None;
        }
        inner.source_schedule.next_deadline()
    }

    /// Returns the next automatic CN IP refresh deadline, or `None` while disabled
    /// or while a CN IP refresh is already in flight.
    pub fn next_cn_ip_deadline(&self) -> Option<Instant> {
        let inner = lock_unpoisoned(&self.inner);
        if !inner.snapshot.cn_ip.enabled || inner.cn_ip_inflight.is_some() {
            return None;
        }
        inner.cn_ip_schedule.next_deadline()
    }

    pub fn set_sing_box_pid(&self, pid: Option<u32>) {
        lock_unpoisoned(&self.inner).snapshot.sing_box_pid = pid;
    }

    pub fn begin_auto_refresh(&self) -> Option<SourceInflightGuard> {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.source_inflight.is_some() {
            return None;
        }
        let (guard, _rx) = self.start_inflight::<RefreshTriggerResponse>(&mut inner, false);
        Some(guard)
    }

    pub fn begin_auto_cn_ip_refresh(&self) -> Option<CnIpInflightGuard> {
        let mut inner = lock_unpoisoned(&self.inner);
        if !inner.snapshot.cn_ip.enabled || inner.cn_ip_inflight.is_some() {
            return None;
        }
        let (guard, _rx) = self.start_inflight::<CnIpRefreshTriggerResponse>(&mut inner, false);
        Some(guard)
    }

    pub(crate) fn start_inflight<R: RefreshSlotResponse>(
        &self,
        inner: &mut ControlInner,
        force: bool,
    ) -> (InflightGuard<R>, RefreshReplyRx<R>) {
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(None);
        let (slot, in_flight) = R::slot_mut(inner);
        *slot = Some(InflightEntry {
            generation,
            force,
            tx: tx.clone(),
        });
        *in_flight = true;
        let guard = InflightGuard {
            generation,
            inner: Arc::clone(&self.inner),
            tx,
            finished: false,
        };
        (guard, rx)
    }

    pub fn record_refresh_outcome(
        &self,
        trigger: RefreshTrigger,
        status: RefreshStatus,
        reason: &str,
        now_instant: Instant,
        now_unix: u64,
    ) {
        let timestamp = format_unix_utc(now_unix);
        let mut inner = lock_unpoisoned(&self.inner);
        match trigger {
            RefreshTrigger::Periodic => {
                inner
                    .source_schedule
                    .on_automatic_outcome(status, now_instant, now_unix);
            }
            RefreshTrigger::Manual => {
                inner
                    .source_schedule
                    .on_manual_outcome(status, now_instant, now_unix);
            }
            RefreshTrigger::Sighup | RefreshTrigger::Netlink => {}
        }
        let consecutive_failures = inner.source_schedule.consecutive_failures();
        let schedule_mode = inner.source_schedule.mode();
        let next_refresh_at = inner.source_schedule.next_refresh_rfc3339();
        let src = &mut inner.snapshot.source;
        src.last_attempt_at = Some(timestamp.clone());
        src.last_trigger = Some(trigger);
        src.last_outcome = Some(status);
        src.last_reason = Some(reason.to_string());
        if status.is_success() {
            src.last_success_at = Some(timestamp.clone());
        }
        if status == RefreshStatus::Applied {
            src.last_applied_at = Some(timestamp);
        }
        src.consecutive_failures = consecutive_failures;
        src.schedule_mode = schedule_mode;
        src.next_refresh_at = next_refresh_at;
        drop(inner);
        let level = if status.is_success() { "info" } else { "warn" };
        self.log_event(
            level,
            format!(
                "source refresh ({}, {}): {}",
                trigger.as_str(),
                status.as_str(),
                reason
            ),
        );
    }

    /// Updates CN IP observability. `RefreshTrigger::Sighup` never mutates the upstream
    /// periodic timer or backoff state.
    pub fn record_cn_ip_outcome(
        &self,
        trigger: RefreshTrigger,
        record: &CnIpRefreshOutcomeRecord,
        now_instant: Instant,
        now_unix: u64,
    ) {
        let timestamp = format_unix_utc(now_unix);
        let mut inner = lock_unpoisoned(&self.inner);
        match trigger {
            RefreshTrigger::Periodic => {
                inner
                    .cn_ip_schedule
                    .on_automatic_outcome(record.status, now_instant, now_unix);
            }
            RefreshTrigger::Manual => {
                inner
                    .cn_ip_schedule
                    .on_manual_outcome(record.status, now_instant, now_unix);
            }
            RefreshTrigger::Sighup | RefreshTrigger::Netlink => {}
        }
        let consecutive_failures = inner.cn_ip_schedule.consecutive_failures();
        let schedule_mode = inner.cn_ip_schedule.mode();
        let next_refresh_at = inner.cn_ip_schedule.next_refresh_rfc3339();
        let cn = &mut inner.snapshot.cn_ip;
        cn.last_attempt_at = Some(timestamp.clone());
        cn.last_trigger = Some(trigger);
        cn.last_outcome = Some(record.status);
        cn.last_reason = Some(record.reason.clone());
        if record.status.is_success() {
            cn.last_success_at = Some(timestamp.clone());
            cn.cidr_count = record.cidr_count;
            if record.update_active_source {
                cn.active_source_url = record.active_source_url.clone();
            }
        } else if record.update_active_source {
            // Partial dual-stack refresh: IPv4 succeeded while IPv6 failed.
            cn.cidr_count = record.cidr_count;
            cn.active_source_url = record.active_source_url.clone();
        }
        if record.status == RefreshStatus::Applied {
            cn.last_applied_at = Some(timestamp.clone());
        }
        if let Some(ref v6) = record.ipv6 {
            cn.ipv6.last_outcome = Some(v6.status);
            cn.ipv6.last_reason = Some(v6.reason.clone());
            if v6.status.is_success() {
                cn.ipv6.cidr_count = v6.cidr_count;
                if v6.update_active_source {
                    cn.ipv6.active_source_url = v6.active_source_url.clone();
                }
            }
            if v6.status == RefreshStatus::Applied {
                cn.ipv6.last_applied_at = Some(timestamp);
            }
        }
        cn.consecutive_failures = consecutive_failures;
        cn.schedule_mode = schedule_mode;
        cn.next_refresh_at = next_refresh_at;
        drop(inner);
        let level = if record.status.is_success() {
            "info"
        } else {
            "warn"
        };
        self.log_event(
            level,
            format!(
                "cn_ip refresh ({}, {}): {}",
                trigger.as_str(),
                record.status.as_str(),
                record.reason
            ),
        );
    }

    /// Triggers or coalesces into an in-flight source refresh and waits for its completion.
    pub async fn refresh_source(&self, force: bool) -> Result<RefreshTriggerResponse> {
        self.trigger_refresh::<RefreshTriggerResponse>(force).await
    }

    /// Triggers or coalesces into an in-flight CN IP refresh and waits for its completion.
    pub async fn refresh_cn_ip(&self, force: bool) -> Result<CnIpRefreshTriggerResponse> {
        {
            let inner = lock_unpoisoned(&self.inner);
            if !inner.snapshot.cn_ip.enabled {
                let reason = inner
                    .cn_ip_disabled_reason
                    .clone()
                    .unwrap_or_else(|| "CN IP refresh is disabled".to_string());
                return Err(CantoError::Config(format!(
                    "CN IP refresh is unavailable: {reason}"
                )));
            }
        }
        self.trigger_refresh::<CnIpRefreshTriggerResponse>(force)
            .await
    }

    pub(crate) async fn trigger_refresh<R: RefreshSlotResponse>(&self, force: bool) -> Result<R> {
        enum Registration<R: RefreshSlotResponse> {
            Join(RefreshReplyRx<R>),
            WaitThenRetry(RefreshReplyRx<R>),
            Dispatch {
                guard: InflightGuard<R>,
                rx: RefreshReplyRx<R>,
            },
        }

        loop {
            let reg = {
                let mut inner = lock_unpoisoned(&self.inner);
                if inner.lifecycle_inflight.is_some() {
                    return Err(CantoError::Conflict(
                        "a gateway lifecycle operation is in progress; cannot start refresh"
                            .to_string(),
                    ));
                }
                if inner.snapshot.lifecycle != GatewayLifecycleState::Running {
                    return Err(CantoError::Conflict(format!(
                        "gateway is not running (state: {})",
                        inner.snapshot.lifecycle.as_str()
                    )));
                }
                if let Some(existing) = R::slot_ref(&inner) {
                    if !force || existing.force {
                        Registration::Join(existing.tx.subscribe())
                    } else {
                        Registration::WaitThenRetry(existing.tx.subscribe())
                    }
                } else {
                    let (guard, rx) = self.start_inflight::<R>(&mut inner, force);
                    Registration::Dispatch { guard, rx }
                }
            };

            match reg {
                Registration::Join(rx) => return await_refresh_reply(rx).await,
                Registration::WaitThenRetry(rx) => {
                    let _ = await_refresh_reply(rx).await;
                }
                Registration::Dispatch { guard, rx } => {
                    if self
                        .cmd_tx
                        .send(R::into_command(force, guard))
                        .await
                        .is_err()
                    {
                        return Err(CantoError::Process(
                            "gateway supervisor is shutting down".to_string(),
                        ));
                    }
                    return await_refresh_reply(rx).await;
                }
            }
        }
    }

    #[cfg(test)]
    fn inflight_subscriber_count<R: RefreshSlotResponse>(&self) -> usize {
        R::slot_ref(&lock_unpoisoned(&self.inner))
            .map(|entry| entry.tx.receiver_count())
            .unwrap_or(0)
    }
}

/// Shared source refresh orchestrator used by both `canto run` and integration tests.
///
/// Returns `Some(PendingRefreshReply)` when `sing-box` must restart before responding
/// to waiting refresh clients, or `None` when the current process stays running.
pub async fn execute_source_refresh<F, V, H>(
    trigger: RefreshTrigger,
    force: bool,
    guard: SourceInflightGuard,
    config_engine: &RuntimeConfigEngine<F, V>,
    control_handle: &GatewayControlHandle,
    on_before_commit: H,
) -> Option<PendingRefreshReply>
where
    F: SourceFetcher,
    V: ConfigValidator,
    H: FnOnce(RuntimeNetworkHints) -> Result<()>,
{
    let report = config_engine
        .refresh_detailed(force, on_before_commit)
        .await;
    control_handle.record_refresh_outcome(
        trigger,
        report.status,
        &report.message,
        Instant::now(),
        now_unix_secs(),
    );

    let source = config_engine.locator().to_string();
    if report.status == RefreshStatus::Applied {
        return Some(PendingRefreshReply::new(
            guard,
            report.status,
            report.message,
            source,
        ));
    }

    let pid = control_handle.snapshot().sing_box_pid;
    guard.complete(Ok(RefreshTriggerResponse {
        status: report.status,
        message: report.message,
        restarted_sing_box: false,
        sing_box_pid: pid,
        source,
    }));
    None
}

/// Shared CN IP refresh orchestrator used by both `canto run` and integration tests.
#[allow(clippy::too_many_arguments)]
pub async fn execute_cn_ip_refresh<F, H>(
    trigger: RefreshTrigger,
    force: bool,
    guard: CnIpInflightGuard,
    work_dir: &Path,
    configured_urls: &[String],
    current_cidrs: &[String],
    fetcher: &F,
    control_handle: &GatewayControlHandle,
    on_before_commit: H,
) where
    F: SourceFetcher,
    H: FnOnce(&[String]) -> Result<()>,
{
    let report = refresh_cn_ip(
        work_dir,
        configured_urls,
        current_cidrs,
        force,
        fetcher,
        on_before_commit,
    )
    .await;
    if report.status.is_success() {
        tracing::info!("{}", report.message);
    } else {
        tracing::warn!("{}", report.message);
    }
    let record = CnIpRefreshOutcomeRecord {
        status: report.status,
        reason: report.message.clone(),
        cidr_count: report.cidr_count,
        active_source_url: report.active_source_url.clone(),
        update_active_source: report.status.is_success(),
        ipv6: None,
    };
    control_handle.record_cn_ip_outcome(trigger, &record, Instant::now(), now_unix_secs());
    guard.complete(Ok(CnIpRefreshTriggerResponse {
        status: report.status,
        message: report.message,
        updated_nft: report.updated_nft,
        cidr_count: report.cidr_count,
        active_source_url: report.active_source_url,
        ipv6_cidr_count: None,
        ipv6_active_source_url: None,
        ipv6_status: None,
    }));
}

/// Reloads `work_dir/cn_ip.txt` on `SIGHUP` without issuing network requests,
/// writing disk files, restarting `sing-box`, or resetting the periodic schedule.
pub fn execute_cn_ip_sighup_reload<H>(
    work_dir: &Path,
    control_handle: &GatewayControlHandle,
    on_apply: H,
) where
    H: FnOnce(Vec<String>) -> Result<bool>,
{
    let current_count = control_handle.snapshot().cn_ip.cidr_count;
    let record = match read_cn_ip_file(work_dir) {
        Ok(Some(cidrs)) => {
            let next_count = cidrs.len();
            let active_source_url = matched_cn_ip_source_url(work_dir, &cidrs);
            match on_apply(cidrs) {
                Ok(true) => CnIpRefreshOutcomeRecord {
                    status: RefreshStatus::Applied,
                    reason: format!("Reloaded {next_count} CN CIDRs from cn_ip.txt on SIGHUP"),
                    cidr_count: next_count,
                    active_source_url,
                    update_active_source: true,
                    ipv6: None,
                },
                Ok(false) => CnIpRefreshOutcomeRecord {
                    status: RefreshStatus::Unchanged,
                    reason: format!("cn_ip.txt unchanged ({next_count} CIDRs) on SIGHUP"),
                    cidr_count: next_count,
                    active_source_url: None,
                    update_active_source: false,
                    ipv6: None,
                },
                Err(e) => {
                    tracing::warn!("Failed to refresh nftables from cn_ip.txt on SIGHUP: {e}");
                    CnIpRefreshOutcomeRecord {
                        status: RefreshStatus::Failed,
                        reason: format!("Failed to apply cn_ip.txt on SIGHUP: {e}"),
                        cidr_count: current_count,
                        active_source_url: None,
                        update_active_source: false,
                        ipv6: None,
                    }
                }
            }
        }
        Ok(None) => {
            tracing::warn!("SIGHUP received, but cn_ip.txt is missing; keeping current @cnip");
            CnIpRefreshOutcomeRecord {
                status: RefreshStatus::Failed,
                reason: "SIGHUP received, but cn_ip.txt is missing; keeping current @cnip"
                    .to_string(),
                cidr_count: current_count,
                active_source_url: None,
                update_active_source: false,
                ipv6: None,
            }
        }
        Err(e) => {
            tracing::warn!("Failed to read cn_ip.txt on SIGHUP: {e}; keeping current @cnip");
            CnIpRefreshOutcomeRecord {
                status: RefreshStatus::Failed,
                reason: format!(
                    "SIGHUP received, but cn_ip.txt is invalid: {e}; keeping current @cnip"
                ),
                cidr_count: current_count,
                active_source_url: None,
                update_active_source: false,
                ipv6: None,
            }
        }
    };
    control_handle.record_cn_ip_outcome(
        RefreshTrigger::Sighup,
        &record,
        Instant::now(),
        now_unix_secs(),
    );
}

async fn await_refresh_reply<R: RefreshSlotResponse>(mut rx: RefreshReplyRx<R>) -> Result<R> {
    loop {
        if let Some(result) = rx.borrow_and_update().clone() {
            return result.map_err(ControlRefreshError::into_canto_error);
        }
        if rx.changed().await.is_err() {
            return Err(CantoError::Process(
                "gateway refresh channel closed unexpectedly".to_string(),
            ));
        }
    }
}

pub(crate) fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
