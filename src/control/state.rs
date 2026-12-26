use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::config::{
    ConfigValidator, RefreshStatus, RuntimeConfigEngine, RuntimeNetworkHints, SourceFetcher,
    SourceLocator, StartupLoadSource,
};
use crate::control::protocol::{
    GatewayStatusSnapshot, RefreshTrigger, RefreshTriggerResponse, SourceObservabilitySnapshot,
};
use crate::control::schedule::SourceRefreshSchedule;
use crate::error::{CantoError, Result};
use crate::time::{format_unix_utc, now_unix_secs};

#[derive(Debug, Clone, PartialEq, Eq)]
enum ControlRefreshError {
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

type RefreshReplyResult = std::result::Result<RefreshTriggerResponse, ControlRefreshError>;
type RefreshReplyTx = watch::Sender<Option<RefreshReplyResult>>;
type RefreshReplyRx = watch::Receiver<Option<RefreshReplyResult>>;

pub struct GatewayCommand {
    pub force: bool,
    pub guard: InflightGuard,
}

#[derive(Debug, Clone)]
struct InflightEntry {
    generation: u64,
    force: bool,
    tx: RefreshReplyTx,
}

struct ControlInner {
    schedule: SourceRefreshSchedule,
    snapshot: GatewayStatusSnapshot,
    inflight: Option<InflightEntry>,
}

/// Completes or aborts a single in-flight refresh operation, ensuring every
/// coalesced waiter is woken even if the supervisor exits or restarts fail.
pub struct InflightGuard {
    generation: u64,
    inner: Arc<Mutex<ControlInner>>,
    tx: RefreshReplyTx,
    finished: bool,
}

impl InflightGuard {
    pub fn complete(mut self, result: std::result::Result<RefreshTriggerResponse, CantoError>) {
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
        if inner
            .inflight
            .as_ref()
            .is_some_and(|entry| entry.generation == self.generation)
        {
            inner.inflight = None;
            inner.snapshot.source.in_flight = false;
        }
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.clear_inflight();
        if !self.finished {
            let _ = self.tx.send(Some(Err(ControlRefreshError::Process(
                "gateway refresh interrupted".to_string(),
            ))));
        }
    }
}

/// Carries an in-flight refresh reply until after `sing-box` finishes restarting.
pub struct PendingRefreshReply {
    guard: InflightGuard,
    status: RefreshStatus,
    message: String,
    source: String,
}

impl PendingRefreshReply {
    pub fn new(
        guard: InflightGuard,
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

/// Shared in-process control handle used by the supervisor, UDS server, and future
/// gateway management surfaces (#88/#89/#90).
///
/// Owns both the observability snapshot and `SourceRefreshSchedule` behind a single mutex
/// to eliminate mirrored state and nested locking.
#[derive(Clone)]
pub struct GatewayControlHandle {
    inner: Arc<Mutex<ControlInner>>,
    cmd_tx: mpsc::Sender<GatewayCommand>,
    next_generation: Arc<AtomicU64>,
}

pub struct InitialStatusConfig {
    pub locator: SourceLocator,
    pub startup_source: StartupLoadSource,
    pub startup_fallback_error: Option<String>,
    pub source_interval: Option<Duration>,
}

impl GatewayControlHandle {
    pub fn new(cfg: InitialStatusConfig) -> (Self, mpsc::Receiver<GatewayCommand>) {
        let (cmd_tx, cmd_rx) = mpsc::channel(16);
        let now_instant = Instant::now();
        let now_unix = now_unix_secs();
        let now = format_unix_utc(now_unix);
        let schedule = SourceRefreshSchedule::new(
            cfg.source_interval,
            cfg.startup_source == StartupLoadSource::CacheFallback,
            now_instant,
            now_unix,
        );
        let snapshot = GatewayStatusSnapshot {
            running: true,
            gateway_pid: std::process::id(),
            started_at: now.clone(),
            sing_box_pid: None,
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
                consecutive_failures: schedule.consecutive_failures(),
                schedule_mode: schedule.mode(),
                next_refresh_at: schedule.next_refresh_rfc3339(),
            },
        };
        let handle = Self {
            inner: Arc::new(Mutex::new(ControlInner {
                schedule,
                snapshot,
                inflight: None,
            })),
            cmd_tx,
            next_generation: Arc::new(AtomicU64::new(1)),
        };
        (handle, cmd_rx)
    }

    pub fn snapshot(&self) -> GatewayStatusSnapshot {
        lock_unpoisoned(&self.inner).snapshot.clone()
    }

    /// Returns the next automatic refresh deadline, or `None` while a refresh is already
    /// in flight so an expired timer never busy-loops behind a manual refresh.
    pub fn next_source_deadline(&self) -> Option<Instant> {
        let inner = lock_unpoisoned(&self.inner);
        if inner.inflight.is_some() {
            return None;
        }
        inner.schedule.next_deadline()
    }

    pub fn set_sing_box_pid(&self, pid: Option<u32>) {
        lock_unpoisoned(&self.inner).snapshot.sing_box_pid = pid;
    }

    pub fn begin_auto_refresh(&self) -> Option<InflightGuard> {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.inflight.is_some() {
            return None;
        }
        let (guard, _rx) = self.start_inflight(&mut inner, false);
        Some(guard)
    }

    fn start_inflight(
        &self,
        inner: &mut ControlInner,
        force: bool,
    ) -> (InflightGuard, RefreshReplyRx) {
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(None);
        inner.inflight = Some(InflightEntry {
            generation,
            force,
            tx: tx.clone(),
        });
        inner.snapshot.source.in_flight = true;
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
                    .schedule
                    .on_automatic_outcome(status, now_instant, now_unix);
            }
            RefreshTrigger::Manual => {
                inner
                    .schedule
                    .on_manual_outcome(status, now_instant, now_unix);
            }
        }
        let consecutive_failures = inner.schedule.consecutive_failures();
        let schedule_mode = inner.schedule.mode();
        let next_refresh_at = inner.schedule.next_refresh_rfc3339();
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
    }

    /// Triggers or coalesces into an in-flight source refresh and waits for its completion.
    pub async fn refresh_source(&self, force: bool) -> Result<RefreshTriggerResponse> {
        enum Registration {
            Join(RefreshReplyRx),
            WaitThenRetry(RefreshReplyRx),
            Dispatch {
                guard: InflightGuard,
                rx: RefreshReplyRx,
            },
        }

        loop {
            let reg = {
                let mut inner = lock_unpoisoned(&self.inner);
                if let Some(existing) = inner.inflight.as_ref() {
                    if !force || existing.force {
                        Registration::Join(existing.tx.subscribe())
                    } else {
                        Registration::WaitThenRetry(existing.tx.subscribe())
                    }
                } else {
                    let (guard, rx) = self.start_inflight(&mut inner, force);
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
                        .send(GatewayCommand { force, guard })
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
    fn inflight_subscriber_count(&self) -> usize {
        lock_unpoisoned(&self.inner)
            .inflight
            .as_ref()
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
    guard: InflightGuard,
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

async fn await_refresh_reply(mut rx: RefreshReplyRx) -> Result<RefreshTriggerResponse> {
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

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::protocol::ScheduleMode;

    fn make_handle() -> (GatewayControlHandle, mpsc::Receiver<GatewayCommand>) {
        GatewayControlHandle::new(InitialStatusConfig {
            locator: SourceLocator::parse("https://example.com/sub").unwrap(),
            startup_source: StartupLoadSource::Live,
            startup_fallback_error: None,
            source_interval: Some(Duration::from_secs(3600)),
        })
    }

    async fn wait_for_subscribers(handle: &GatewayControlHandle, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while handle.inflight_subscriber_count() < expected {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {expected} inflight subscribers"
            );
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn test_singleflight_coalesces_manual_and_auto_refreshes() {
        let (handle, mut cmd_rx) = make_handle();
        let h1 = handle.clone();
        let h2 = handle.clone();

        let t1 = tokio::spawn(async move { h1.refresh_source(false).await });
        let cmd = cmd_rx.recv().await.unwrap();
        assert!(handle.snapshot().source.in_flight);
        assert!(handle.next_source_deadline().is_none());

        let t2 = tokio::spawn(async move { h2.refresh_source(false).await });
        wait_for_subscribers(&handle, 2).await;
        assert!(cmd_rx.try_recv().is_err());

        cmd.guard.complete(Ok(RefreshTriggerResponse {
            status: RefreshStatus::NotModified,
            message: "HTTP 304".to_string(),
            restarted_sing_box: false,
            sing_box_pid: Some(1234),
            source: "https://example.com/sub".to_string(),
        }));

        let r1 = t1.await.unwrap().unwrap();
        let r2 = t2.await.unwrap().unwrap();
        assert_eq!(r1.status, RefreshStatus::NotModified);
        assert_eq!(r2.status, RefreshStatus::NotModified);
        assert!(!handle.snapshot().source.in_flight);
        assert!(handle.next_source_deadline().is_some());
    }

    #[tokio::test]
    async fn test_dropped_guard_wakes_waiters_as_process_error_and_clears_inflight() {
        let (handle, _cmd_rx) = make_handle();
        let guard = handle.begin_auto_refresh().unwrap();
        assert!(handle.snapshot().source.in_flight);

        let waiter = {
            let h = handle.clone();
            tokio::spawn(async move { h.refresh_source(false).await })
        };
        wait_for_subscribers(&handle, 1).await;
        drop(guard);

        let err = waiter.await.unwrap().unwrap_err();
        assert!(matches!(err, CantoError::Process(_)), "{err:?}");
        assert!(err.to_string().contains("interrupted"));
        assert!(!handle.snapshot().source.in_flight);
    }

    #[tokio::test]
    async fn test_force_waits_for_non_force_then_dispatches() {
        let (handle, mut cmd_rx) = make_handle();
        let guard = handle.begin_auto_refresh().unwrap();

        let h = handle.clone();
        let waiter = tokio::spawn(async move { h.refresh_source(true).await });
        wait_for_subscribers(&handle, 1).await;
        assert!(cmd_rx.try_recv().is_err());

        guard.complete(Ok(RefreshTriggerResponse {
            status: RefreshStatus::NotModified,
            message: "304".to_string(),
            restarted_sing_box: false,
            sing_box_pid: Some(10),
            source: "https://example.com/sub".to_string(),
        }));

        let forced_cmd = cmd_rx.recv().await.unwrap();
        assert!(forced_cmd.force);
        forced_cmd.guard.complete(Ok(RefreshTriggerResponse {
            status: RefreshStatus::Applied,
            message: "applied".to_string(),
            restarted_sing_box: true,
            sing_box_pid: Some(20),
            source: "https://example.com/sub".to_string(),
        }));

        let res = waiter.await.unwrap().unwrap();
        assert_eq!(res.status, RefreshStatus::Applied);
        assert_eq!(res.sing_box_pid, Some(20));

        handle.record_refresh_outcome(
            RefreshTrigger::Manual,
            RefreshStatus::Applied,
            "applied",
            Instant::now(),
            1_767_225_600,
        );
        let snap = handle.snapshot();
        assert_eq!(snap.source.schedule_mode, ScheduleMode::Periodic);
        assert_eq!(snap.source.last_outcome, Some(RefreshStatus::Applied));
        assert_eq!(
            snap.source.last_applied_at.as_deref(),
            Some("2026-01-01T00:00:00Z")
        );
    }
}
