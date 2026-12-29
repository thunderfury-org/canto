use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::control::protocol::{RecoveryMode, RecoveryObservabilitySnapshot, RecoveryTrigger};
use crate::control::state::{ControlInner, GatewayControlHandle, lock_unpoisoned};
use crate::time::{format_unix_utc, now_unix_secs};

/// Built-in capped exponential backoff ladder for gateway process recovery (5s -> 15s -> 30s -> 60s -> 300s).
pub const DEFAULT_RECOVERY_BACKOFF_STEPS: &[Duration] = &[
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(300),
];

/// Continuous healthy runtime required before resetting `consecutive_failures` to `0`.
pub const DEFAULT_RECOVERY_STABILITY_WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryPolicy {
    pub backoff_steps: Vec<Duration>,
    pub stability_window: Duration,
}

impl Default for RecoveryPolicy {
    fn default() -> Self {
        Self {
            backoff_steps: DEFAULT_RECOVERY_BACKOFF_STEPS.to_vec(),
            stability_window: DEFAULT_RECOVERY_STABILITY_WINDOW,
        }
    }
}

impl RecoveryPolicy {
    pub fn backoff_delay(&self, consecutive_failures: u32) -> Duration {
        let steps = if self.backoff_steps.is_empty() {
            DEFAULT_RECOVERY_BACKOFF_STEPS
        } else {
            self.backoff_steps.as_slice()
        };
        let idx = (consecutive_failures.saturating_sub(1) as usize).min(steps.len() - 1);
        steps[idx]
    }
}

fn ceil_duration_secs(delay: Duration) -> u64 {
    delay
        .as_secs()
        .saturating_add(u64::from(delay.subsec_nanos() > 0))
}

/// Pure state machine managing gateway auto-recovery delays, capped backoff progression,
/// stability reset deadlines, and memory-only observability snapshots.
#[derive(Debug, Clone)]
pub struct RecoverySchedule {
    policy: RecoveryPolicy,
    mode: RecoveryMode,
    startup_delay_secs: u64,
    in_flight: bool,
    consecutive_failures: u32,
    last_attempt_at: Option<String>,
    next_attempt_at: Option<String>,
    last_trigger: Option<RecoveryTrigger>,
    next_deadline: Option<Instant>,
    stability_deadline: Option<Instant>,
}

impl RecoverySchedule {
    pub fn new(policy: RecoveryPolicy, startup_delay_secs: u64) -> Self {
        Self {
            policy,
            mode: RecoveryMode::Idle,
            startup_delay_secs,
            in_flight: false,
            consecutive_failures: 0,
            last_attempt_at: None,
            next_attempt_at: None,
            last_trigger: None,
            next_deadline: None,
            stability_deadline: None,
        }
    }

    pub fn set_policy(&mut self, policy: RecoveryPolicy) {
        self.policy = policy;
    }

    pub fn set_startup_delay_secs(&mut self, secs: u64) {
        self.startup_delay_secs = secs;
    }

    pub fn schedule_startup_delay(&mut self, secs: u64, now: Instant, now_unix: u64) {
        self.mode = RecoveryMode::StartupDelay;
        self.startup_delay_secs = secs;
        self.consecutive_failures = 0;
        self.in_flight = false;
        self.last_attempt_at = None;
        self.next_deadline = Some(now + Duration::from_secs(secs));
        self.next_attempt_at = Some(format_unix_utc(now_unix.saturating_add(secs)));
        self.last_trigger = Some(RecoveryTrigger::StartupDelay);
        self.stability_deadline = None;
    }

    pub fn begin_attempt(&mut self, now_unix: u64, trigger: Option<RecoveryTrigger>) {
        self.in_flight = true;
        self.last_attempt_at = Some(format_unix_utc(now_unix));
        self.next_deadline = None;
        self.next_attempt_at = None;
        if let Some(t) = trigger {
            self.last_trigger = Some(t);
        }
    }

    pub fn set_in_flight(&mut self, in_flight: bool) {
        self.in_flight = in_flight;
    }

    pub fn on_entered_running(&mut self, now: Instant) {
        self.mode = RecoveryMode::Idle;
        self.in_flight = false;
        self.next_deadline = None;
        self.next_attempt_at = None;
        if self.consecutive_failures > 0 && !self.policy.stability_window.is_zero() {
            self.stability_deadline = Some(now + self.policy.stability_window);
        } else {
            self.consecutive_failures = 0;
            self.stability_deadline = None;
        }
    }

    pub fn mark_stable(&mut self) -> bool {
        if self.consecutive_failures > 0 || self.stability_deadline.is_some() {
            self.consecutive_failures = 0;
            self.stability_deadline = None;
            true
        } else {
            false
        }
    }

    pub fn schedule_backoff(
        &mut self,
        trigger: RecoveryTrigger,
        record_attempt: bool,
        now: Instant,
        now_unix: u64,
    ) -> (u32, Duration) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        let delay = self.policy.backoff_delay(self.consecutive_failures);
        let delay_secs = ceil_duration_secs(delay);
        self.mode = RecoveryMode::BackoffRetry;
        self.in_flight = false;
        self.stability_deadline = None;
        self.next_deadline = Some(now + delay);
        self.next_attempt_at = Some(format_unix_utc(now_unix.saturating_add(delay_secs)));
        self.last_trigger = Some(trigger);
        if record_attempt {
            self.last_attempt_at = Some(format_unix_utc(now_unix));
        }
        (self.consecutive_failures, delay)
    }

    pub fn cancel(&mut self) {
        self.mode = RecoveryMode::Idle;
        self.in_flight = false;
        self.consecutive_failures = 0;
        self.next_deadline = None;
        self.next_attempt_at = None;
        self.stability_deadline = None;
        self.last_trigger = None;
    }

    pub fn snapshot(&self) -> RecoveryObservabilitySnapshot {
        RecoveryObservabilitySnapshot {
            mode: self.mode,
            startup_delay_secs: self.startup_delay_secs,
            in_flight: self.in_flight,
            consecutive_failures: self.consecutive_failures,
            last_attempt_at: self.last_attempt_at.clone(),
            next_attempt_at: self.next_attempt_at.clone(),
            last_trigger: self.last_trigger,
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.next_deadline
    }

    pub fn stability_deadline(&self) -> Option<Instant> {
        self.stability_deadline
    }

    pub fn mode(&self) -> RecoveryMode {
        self.mode
    }

    pub fn last_trigger(&self) -> Option<RecoveryTrigger> {
        self.last_trigger
    }
}

/// Holds the shared `lifecycle_inflight` exclusivity slot for a supervisor-driven automatic
/// start attempt so manual commands return `Conflict` until the attempt settles or drops.
pub struct AutoRecoveryGuard {
    generation: u64,
    inner: Arc<Mutex<ControlInner>>,
}

impl Drop for AutoRecoveryGuard {
    fn drop(&mut self) {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.lifecycle_inflight == Some(self.generation) {
            inner.lifecycle_inflight = None;
            inner.lifecycle_free_notify.notify_waiters();
        }
        inner.recovery.set_in_flight(false);
        inner.snapshot.recovery = inner.recovery.snapshot();
    }
}

fn any_inflight(inner: &ControlInner) -> bool {
    inner.lifecycle_inflight.is_some()
        || inner.sing_box_inflight.is_some()
        || inner.source_inflight.is_some()
        || inner.cn_ip_inflight.is_some()
}

impl GatewayControlHandle {
    pub fn configure_recovery(&self, policy: RecoveryPolicy, startup_delay_secs: u64) {
        let mut inner = lock_unpoisoned(&self.inner);
        inner.recovery.set_policy(policy);
        inner.recovery.set_startup_delay_secs(startup_delay_secs);
        inner.snapshot.recovery = inner.recovery.snapshot();
    }

    pub fn set_recovery_startup_delay_secs(&self, startup_delay_secs: u64) {
        let mut inner = lock_unpoisoned(&self.inner);
        inner.recovery.set_startup_delay_secs(startup_delay_secs);
        inner.snapshot.recovery = inner.recovery.snapshot();
    }

    pub fn schedule_startup_delay(&self, startup_delay_secs: u64, now: Instant, now_unix: u64) {
        let mut inner = lock_unpoisoned(&self.inner);
        inner
            .recovery
            .schedule_startup_delay(startup_delay_secs, now, now_unix);
        inner.snapshot.recovery = inner.recovery.snapshot();
    }

    pub fn begin_auto_recovery_attempt(
        &self,
        trigger: Option<RecoveryTrigger>,
    ) -> Option<AutoRecoveryGuard> {
        let mut inner = lock_unpoisoned(&self.inner);
        if any_inflight(&inner) {
            return None;
        }
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        inner.lifecycle_inflight = Some(generation);
        inner.recovery.begin_attempt(now_unix_secs(), trigger);
        inner.snapshot.recovery = inner.recovery.snapshot();
        Some(AutoRecoveryGuard {
            generation,
            inner: Arc::clone(&self.inner),
        })
    }

    /// Returns the standby recovery deadline, or `(None, true)` when a deadline is active
    /// while another operation still holds an inflight slot so the loop waits on `Notify`.
    pub fn standby_recovery_wait(&self) -> (Option<Instant>, bool) {
        let inner = lock_unpoisoned(&self.inner);
        let Some(deadline) = inner.recovery.next_deadline() else {
            return (None, false);
        };
        if any_inflight(&inner) {
            (None, true)
        } else {
            (Some(deadline), false)
        }
    }

    pub fn lifecycle_free_notify(&self) -> Arc<Notify> {
        Arc::clone(&lock_unpoisoned(&self.inner).lifecycle_free_notify)
    }

    pub fn next_recovery_stability_deadline(&self) -> Option<Instant> {
        lock_unpoisoned(&self.inner).recovery.stability_deadline()
    }

    pub fn on_recovery_entered_running(&self, now: Instant) {
        let mut inner = lock_unpoisoned(&self.inner);
        inner.recovery.on_entered_running(now);
        inner.snapshot.recovery = inner.recovery.snapshot();
    }

    pub fn mark_recovery_stable(&self) {
        let cleared = {
            let mut inner = lock_unpoisoned(&self.inner);
            let cleared = inner.recovery.mark_stable();
            if cleared {
                inner.snapshot.recovery = inner.recovery.snapshot();
            }
            cleared
        };
        if cleared {
            self.log_event(
                "info",
                "gateway stayed healthy through stability window; recovery failure counter reset",
            );
        }
    }

    pub fn schedule_recovery_backoff(
        &self,
        trigger: RecoveryTrigger,
        record_attempt: bool,
        now: Instant,
        now_unix: u64,
    ) -> (u32, Duration) {
        let (failures, delay, next_attempt_at) = {
            let mut inner = lock_unpoisoned(&self.inner);
            let (failures, delay) =
                inner
                    .recovery
                    .schedule_backoff(trigger, record_attempt, now, now_unix);
            inner.snapshot.recovery = inner.recovery.snapshot();
            (
                failures,
                delay,
                inner.snapshot.recovery.next_attempt_at.clone(),
            )
        };
        self.log_event(
            "warn",
            format!(
                "gateway recovery scheduled (trigger={}, attempt={}, delay={:?}, next_attempt_at={})",
                trigger.as_str(),
                failures,
                delay,
                next_attempt_at.as_deref().unwrap_or("none")
            ),
        );
        (failures, delay)
    }

    pub fn cancel_recovery(&self) -> bool {
        let mut inner = lock_unpoisoned(&self.inner);
        let was_active = inner.recovery.mode() != RecoveryMode::Idle;
        inner.recovery.cancel();
        inner.snapshot.recovery = inner.recovery.snapshot();
        was_active
    }

    pub fn recovery_mode(&self) -> RecoveryMode {
        lock_unpoisoned(&self.inner).recovery.mode()
    }

    pub fn recovery_last_trigger(&self) -> Option<RecoveryTrigger> {
        lock_unpoisoned(&self.inner).recovery.last_trigger()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{SourceLocator, StartupLoadSource};
    use crate::control::{
        GatewayLifecycleState, GatewayStatusSnapshot, InitialCnIpStatusConfig,
        InitialLifecycleConfig, InitialSingBoxStatusConfig, InitialStatusConfig,
    };
    use crate::error::CantoError;

    fn make_handle() -> (
        GatewayControlHandle,
        tokio::sync::mpsc::Receiver<crate::control::GatewayCommand>,
    ) {
        GatewayControlHandle::new_with_lifecycle(InitialLifecycleConfig {
            lifecycle: GatewayLifecycleState::Stopped,
            last_error: None,
            network_capture_active: false,
            clash_api_ui_url: None,
            status: InitialStatusConfig {
                locator: SourceLocator::parse("https://example.com/sub.json").unwrap(),
                startup_source: StartupLoadSource::File,
                startup_fallback_error: None,
                source_interval: None,
                cn_ip: InitialCnIpStatusConfig::disabled(Vec::new(), "not running"),
                sing_box: InitialSingBoxStatusConfig::default(),
            },
        })
    }

    #[test]
    fn test_recovery_backoff_ladder_and_empty_policy_fallback() {
        let t0 = Instant::now();
        let mut sched = RecoverySchedule::new(RecoveryPolicy::default(), 0);
        let expected_secs = [5u64, 15, 30, 60, 300, 300];
        for (idx, secs) in expected_secs.iter().enumerate() {
            let (failures, delay) =
                sched.schedule_backoff(RecoveryTrigger::BootFailure, true, t0, 1_000);
            assert_eq!(failures, (idx + 1) as u32);
            assert_eq!(delay, Duration::from_secs(*secs));
            let snap = sched.snapshot();
            assert_eq!(snap.mode, RecoveryMode::BackoffRetry);
            assert_eq!(snap.consecutive_failures, (idx + 1) as u32);
            assert_eq!(snap.last_trigger, Some(RecoveryTrigger::BootFailure));
            assert_eq!(snap.last_attempt_at, Some(format_unix_utc(1_000)));
            assert_eq!(snap.next_attempt_at, Some(format_unix_utc(1_000 + secs)));
        }

        // Empty backoff_steps falls back to default ladder without panicking.
        let empty = RecoveryPolicy {
            backoff_steps: Vec::new(),
            stability_window: Duration::from_secs(60),
        };
        assert_eq!(empty.backoff_delay(1), Duration::from_secs(5));
        assert_eq!(empty.backoff_delay(99), Duration::from_secs(300));
    }

    #[test]
    fn test_recovery_stability_window_escalates_before_window_and_resets_after() {
        let t0 = Instant::now();
        let mut sched = RecoverySchedule::new(RecoveryPolicy::default(), 0);

        let (f1, d1) = sched.schedule_backoff(RecoveryTrigger::ChildExit, false, t0, 1_000);
        assert_eq!((f1, d1), (1, Duration::from_secs(5)));

        // Entering Running clears mode & next_attempt_at but preserves counter until stability deadline.
        sched.on_entered_running(t0);
        let running_snap = sched.snapshot();
        assert_eq!(running_snap.mode, RecoveryMode::Idle);
        assert_eq!(running_snap.next_attempt_at, None);
        assert_eq!(running_snap.consecutive_failures, 1);
        assert_eq!(
            sched.stability_deadline(),
            Some(t0 + Duration::from_secs(60))
        );

        // Crashing before stability window expires escalates to step 2 (15s).
        let (f2, d2) = sched.schedule_backoff(RecoveryTrigger::ChildExit, false, t0, 1_010);
        assert_eq!((f2, d2), (2, Duration::from_secs(15)));

        // Reaching stability window resets counter back to 0 so the next failure starts at 5s.
        sched.on_entered_running(t0);
        assert!(sched.mark_stable());
        assert!(!sched.mark_stable());
        assert_eq!(sched.snapshot().consecutive_failures, 0);
        assert!(sched.stability_deadline().is_none());

        let (f3, d3) = sched.schedule_backoff(RecoveryTrigger::ChildExit, false, t0, 1_100);
        assert_eq!((f3, d3), (1, Duration::from_secs(5)));
    }

    #[test]
    fn test_recovery_startup_delay_cancel_and_subsec_rounding() {
        let t0 = Instant::now();
        let mut sched = RecoverySchedule::new(
            RecoveryPolicy {
                backoff_steps: vec![Duration::from_millis(80)],
                stability_window: Duration::from_millis(200),
            },
            30,
        );

        sched.schedule_startup_delay(30, t0, 2_000);
        let snap = sched.snapshot();
        assert_eq!(snap.mode, RecoveryMode::StartupDelay);
        assert_eq!(snap.startup_delay_secs, 30);
        assert_eq!(snap.last_trigger, Some(RecoveryTrigger::StartupDelay));
        assert_eq!(snap.next_attempt_at, Some(format_unix_utc(2_030)));
        assert_eq!(snap.last_attempt_at, None);

        sched.cancel();
        let cancelled = sched.snapshot();
        assert_eq!(cancelled.mode, RecoveryMode::Idle);
        assert_eq!(cancelled.startup_delay_secs, 30);
        assert_eq!(cancelled.consecutive_failures, 0);
        assert_eq!(cancelled.next_attempt_at, None);
        assert_eq!(cancelled.last_trigger, None);

        // Sub-second test delay advances RFC3339 timestamp by 1s instead of truncating to 0s.
        let (_, delay) = sched.schedule_backoff(RecoveryTrigger::BootFailure, true, t0, 2_000);
        assert_eq!(delay, Duration::from_millis(80));
        assert_eq!(
            sched.snapshot().next_attempt_at,
            Some(format_unix_utc(2_001))
        );
    }

    #[test]
    fn test_gateway_status_snapshot_deserializes_without_recovery_field() {
        let (handle, _rx) = make_handle();
        let mut value = serde_json::to_value(handle.snapshot()).unwrap();
        value.as_object_mut().unwrap().remove("recovery");

        let parsed: GatewayStatusSnapshot = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.recovery, RecoveryObservabilitySnapshot::default());
        assert_eq!(parsed.recovery.mode, RecoveryMode::Idle);
        assert_eq!(parsed.recovery.startup_delay_secs, 0);
    }

    #[tokio::test]
    async fn test_auto_recovery_guard_exclusivity_wait_and_drop_cleanup() {
        let (handle, _rx) = make_handle();
        let t0 = Instant::now();
        handle.schedule_startup_delay(10, t0, 1_000);
        assert!(matches!(handle.standby_recovery_wait(), (Some(_), false)));

        let guard = handle
            .begin_auto_recovery_attempt(Some(RecoveryTrigger::StartupDelay))
            .expect("expected auto recovery slot");
        assert!(handle.snapshot().recovery.in_flight);
        assert!(handle.snapshot().recovery.last_attempt_at.is_some());
        assert!(handle.snapshot().recovery.next_attempt_at.is_none());

        // Second auto attempt and manual lifecycle commands are rejected while guard is held.
        assert!(handle.begin_auto_recovery_attempt(None).is_none());
        let err = handle.stop_gateway().await.unwrap_err();
        assert!(matches!(err, CantoError::Conflict(_)), "{err}");

        // Scheduling while another inflight slot is held reports wait_lifecycle_free = true.
        let notify = handle.lifecycle_free_notify();
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        handle.schedule_startup_delay(10, t0, 1_000);
        assert_eq!(handle.standby_recovery_wait(), (None, true));

        drop(guard);
        assert!(!handle.snapshot().recovery.in_flight);
        assert!(matches!(handle.standby_recovery_wait(), (Some(_), false)));
        tokio::time::timeout(Duration::from_millis(200), notified)
            .await
            .expect("expected lifecycle_free_notify wakeup on drop");
    }
}
