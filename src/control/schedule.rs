use std::time::Duration;
use tokio::time::Instant;

use crate::config::RefreshStatus;
use crate::control::protocol::ScheduleMode;
use crate::time::format_unix_utc;

/// Built-in capped exponential backoff ladder (5m -> 15m -> 1h -> 4h).
pub const BACKOFF_STEPS_SECS: &[u64] = &[300, 900, 3600, 14_400];

/// Startup catch-up buffer applied when a persisted periodic asset is overdue or nearly due,
/// avoiding races with `sing-box` cold start under `local = true`.
pub const OVERDUE_STARTUP_BUFFER: Duration = Duration::from_secs(30);

/// Pure state machine scheduling automatic periodic refreshes with bounded backoff.
#[derive(Debug, Clone)]
pub struct RefreshSchedule {
    base_interval: Option<Duration>,
    consecutive_failures: u32,
    mode: ScheduleMode,
    next_deadline: Option<Instant>,
    next_refresh_unix: Option<u64>,
}

pub type SourceRefreshSchedule = RefreshSchedule;

impl RefreshSchedule {
    pub fn new(
        base_interval: Option<Duration>,
        startup_cache_fallback: bool,
        now: Instant,
        now_unix: u64,
    ) -> Self {
        let Some(base) = base_interval.filter(|d| !d.is_zero()) else {
            return Self::disabled();
        };

        if startup_cache_fallback {
            let delay = backoff_delay(1, base);
            Self {
                base_interval: Some(base),
                consecutive_failures: 1,
                mode: ScheduleMode::BackoffRetry,
                next_deadline: Some(now + delay),
                next_refresh_unix: Some(now_unix.saturating_add(delay.as_secs())),
            }
        } else {
            Self::periodic_after(base, base, now, now_unix)
        }
    }

    /// Initializes a periodic schedule anchored to an asset's last known update timestamp.
    /// When overdue or within `OVERDUE_STARTUP_BUFFER`, delays catch-up by
    /// `min(OVERDUE_STARTUP_BUFFER, base_interval)`.
    pub fn new_with_last_updated(
        base_interval: Option<Duration>,
        last_updated_unix: Option<u64>,
        downloaded_on_startup: bool,
        now: Instant,
        now_unix: u64,
    ) -> Self {
        let Some(base) = base_interval.filter(|d| !d.is_zero()) else {
            return Self::disabled();
        };
        if downloaded_on_startup {
            return Self::periodic_after(base, base, now, now_unix);
        }

        let buffer = OVERDUE_STARTUP_BUFFER.min(base);
        let delay = match last_updated_unix {
            Some(last_unix) => {
                let elapsed = Duration::from_secs(now_unix.saturating_sub(last_unix));
                let remaining = base.saturating_sub(elapsed);
                if remaining < OVERDUE_STARTUP_BUFFER {
                    buffer
                } else {
                    remaining
                }
            }
            None => buffer,
        };
        Self::periodic_after(base, delay, now, now_unix)
    }

    fn disabled() -> Self {
        Self {
            base_interval: None,
            consecutive_failures: 0,
            mode: ScheduleMode::Disabled,
            next_deadline: None,
            next_refresh_unix: None,
        }
    }

    fn periodic_after(base: Duration, delay: Duration, now: Instant, now_unix: u64) -> Self {
        Self {
            base_interval: Some(base),
            consecutive_failures: 0,
            mode: ScheduleMode::Periodic,
            next_deadline: Some(now + delay),
            next_refresh_unix: Some(now_unix.saturating_add(delay.as_secs())),
        }
    }

    pub fn on_automatic_outcome(&mut self, status: RefreshStatus, now: Instant, now_unix: u64) {
        let Some(base) = self.base_interval else {
            return;
        };

        if status.is_success() {
            self.reset_periodic(base, now, now_unix);
        } else {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            let delay = backoff_delay(self.consecutive_failures, base);
            self.mode = ScheduleMode::BackoffRetry;
            self.next_deadline = Some(now + delay);
            self.next_refresh_unix = Some(now_unix.saturating_add(delay.as_secs()));
        }
    }

    /// Manual failure records observability only and never shifts the background schedule
    /// into backoff; manual success clears backoff and restarts a fresh normal interval.
    pub fn on_manual_outcome(&mut self, status: RefreshStatus, now: Instant, now_unix: u64) {
        if !status.is_success() {
            return;
        }
        if let Some(base) = self.base_interval {
            self.reset_periodic(base, now, now_unix);
        }
    }

    fn reset_periodic(&mut self, base: Duration, now: Instant, now_unix: u64) {
        self.consecutive_failures = 0;
        self.mode = ScheduleMode::Periodic;
        self.next_deadline = Some(now + base);
        self.next_refresh_unix = Some(now_unix.saturating_add(base.as_secs()));
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.next_deadline
    }

    pub fn next_refresh_rfc3339(&self) -> Option<String> {
        self.next_refresh_unix.map(format_unix_utc)
    }

    pub fn mode(&self) -> ScheduleMode {
        self.mode
    }

    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }
}

pub fn backoff_delay(consecutive_failures: u32, base: Duration) -> Duration {
    let idx = consecutive_failures.saturating_sub(1) as usize;
    let step_secs = BACKOFF_STEPS_SECS[idx.min(BACKOFF_STEPS_SECS.len() - 1)];
    Duration::from_secs(step_secs).min(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_backoff_ladder_and_cap_by_base_interval() {
        let base = Duration::from_secs(86_400);
        let t0 = Instant::now();
        let mut sched = SourceRefreshSchedule::new(Some(base), false, t0, 1000);
        assert_eq!(sched.mode(), ScheduleMode::Periodic);
        assert_eq!(sched.consecutive_failures(), 0);
        assert_eq!(sched.next_refresh_unix, Some(1000 + 86_400));

        let expected = [300u64, 900, 3600, 14_400, 14_400];
        for (i, secs) in expected.iter().enumerate() {
            sched.on_automatic_outcome(RefreshStatus::Failed, t0, 1000);
            assert_eq!(sched.mode(), ScheduleMode::BackoffRetry);
            assert_eq!(sched.consecutive_failures(), (i + 1) as u32);
            assert_eq!(sched.next_refresh_unix, Some(1000 + secs));
        }

        sched.on_automatic_outcome(RefreshStatus::NotModified, t0, 2000);
        assert_eq!(sched.mode(), ScheduleMode::Periodic);
        assert_eq!(sched.consecutive_failures(), 0);
        assert_eq!(sched.next_refresh_unix, Some(2000 + 86_400));

        // Base interval smaller than 5m caps every backoff step.
        let mut short_sched =
            SourceRefreshSchedule::new(Some(Duration::from_secs(2)), true, t0, 100);
        assert_eq!(short_sched.mode(), ScheduleMode::BackoffRetry);
        assert_eq!(short_sched.next_refresh_unix, Some(102));
        short_sched.on_automatic_outcome(RefreshStatus::Failed, t0, 200);
        assert_eq!(short_sched.next_refresh_unix, Some(202));

        // 600s base caps 900s / 3600s / 14400s steps at 600s.
        let mut mid_sched =
            SourceRefreshSchedule::new(Some(Duration::from_secs(600)), false, t0, 0);
        mid_sched.on_automatic_outcome(RefreshStatus::Failed, t0, 0);
        assert_eq!(mid_sched.next_refresh_unix, Some(300));
        mid_sched.on_automatic_outcome(RefreshStatus::Failed, t0, 0);
        assert_eq!(mid_sched.next_refresh_unix, Some(600));
    }

    #[test]
    fn test_disabled_schedule_ignores_startup_fallback() {
        let t0 = Instant::now();
        let sched = SourceRefreshSchedule::new(None, true, t0, 1000);
        assert_eq!(sched.mode(), ScheduleMode::Disabled);
        assert!(sched.next_deadline().is_none());
        assert!(sched.next_refresh_rfc3339().is_none());
        assert_eq!(sched.consecutive_failures(), 0);

        let zero_sched = SourceRefreshSchedule::new(Some(Duration::ZERO), true, t0, 1000);
        assert_eq!(zero_sched.mode(), ScheduleMode::Disabled);
        assert!(zero_sched.next_deadline().is_none());
    }

    #[test]
    fn test_manual_outcome_failure_keeps_schedule_and_success_resets() {
        let t0 = Instant::now();
        let base = Duration::from_secs(86_400);
        let mut sched = SourceRefreshSchedule::new(Some(base), false, t0, 1000);

        sched.on_manual_outcome(RefreshStatus::Failed, t0, 1100);
        assert_eq!(sched.mode(), ScheduleMode::Periodic);
        assert_eq!(sched.consecutive_failures(), 0);
        assert_eq!(sched.next_refresh_unix, Some(1000 + 86_400));

        sched.on_automatic_outcome(RefreshStatus::Failed, t0, 1200);
        assert_eq!(sched.mode(), ScheduleMode::BackoffRetry);
        assert_eq!(sched.consecutive_failures(), 1);
        let retry_at = sched.next_refresh_unix;

        sched.on_manual_outcome(RefreshStatus::Failed, t0, 1300);
        assert_eq!(sched.mode(), ScheduleMode::BackoffRetry);
        assert_eq!(sched.consecutive_failures(), 1);
        assert_eq!(sched.next_refresh_unix, retry_at);

        sched.on_manual_outcome(RefreshStatus::Applied, t0, 1400);
        assert_eq!(sched.mode(), ScheduleMode::Periodic);
        assert_eq!(sched.consecutive_failures(), 0);
        assert_eq!(sched.next_refresh_unix, Some(1400 + 86_400));
    }

    #[test]
    fn test_new_with_last_updated_remaining_overdue_and_short_interval() {
        let t0 = Instant::now();
        let week = Duration::from_secs(7 * 86_400);
        let now_unix = 2_000_000u64;

        // Disabled (None / 0)
        let disabled = RefreshSchedule::new_with_last_updated(None, Some(0), false, t0, now_unix);
        assert_eq!(disabled.mode(), ScheduleMode::Disabled);
        assert!(disabled.next_deadline().is_none());
        let zero = RefreshSchedule::new_with_last_updated(
            Some(Duration::ZERO),
            Some(0),
            false,
            t0,
            now_unix,
        );
        assert_eq!(zero.mode(), ScheduleMode::Disabled);

        // Freshly downloaded on startup schedules a full interval.
        let fresh = RefreshSchedule::new_with_last_updated(
            Some(week),
            Some(now_unix - 10 * 86_400),
            true,
            t0,
            now_unix,
        );
        assert_eq!(fresh.mode(), ScheduleMode::Periodic);
        assert_eq!(fresh.next_refresh_unix, Some(now_unix + week.as_secs()));

        // Updated 1 day ago -> remaining 6 days.
        let remaining = RefreshSchedule::new_with_last_updated(
            Some(week),
            Some(now_unix - 86_400),
            false,
            t0,
            now_unix,
        );
        assert_eq!(remaining.mode(), ScheduleMode::Periodic);
        assert_eq!(remaining.next_refresh_unix, Some(now_unix + 6 * 86_400));

        // Overdue (10 days ago) -> 30s startup buffer.
        let overdue = RefreshSchedule::new_with_last_updated(
            Some(week),
            Some(now_unix - 10 * 86_400),
            false,
            t0,
            now_unix,
        );
        assert_eq!(overdue.mode(), ScheduleMode::Periodic);
        assert_eq!(overdue.consecutive_failures(), 0);
        assert_eq!(
            overdue.next_refresh_unix,
            Some(now_unix + OVERDUE_STARTUP_BUFFER.as_secs())
        );

        // Remaining < 30s (15s left) -> 30s startup buffer.
        let nearly_due = RefreshSchedule::new_with_last_updated(
            Some(week),
            Some(now_unix - (week.as_secs() - 15)),
            false,
            t0,
            now_unix,
        );
        assert_eq!(nearly_due.next_refresh_unix, Some(now_unix + 30));

        // Short interval (10s) when overdue -> capped at min(30s, 10s) = 10s.
        let short_overdue = RefreshSchedule::new_with_last_updated(
            Some(Duration::from_secs(10)),
            Some(now_unix - 100),
            false,
            t0,
            now_unix,
        );
        assert_eq!(short_overdue.next_refresh_unix, Some(now_unix + 10));

        // Unknown timestamp -> min(30s, interval).
        let unknown = RefreshSchedule::new_with_last_updated(Some(week), None, false, t0, now_unix);
        assert_eq!(unknown.mode(), ScheduleMode::Periodic);
        assert_eq!(unknown.next_refresh_unix, Some(now_unix + 30));

        // Catch-up 304 resets full interval; catch-up failure shifts into BackoffRetry (capped by interval).
        let mut after_304 = overdue.clone();
        after_304.on_automatic_outcome(RefreshStatus::NotModified, t0, now_unix + 30);
        assert_eq!(after_304.mode(), ScheduleMode::Periodic);
        assert_eq!(after_304.consecutive_failures(), 0);
        assert_eq!(
            after_304.next_refresh_unix,
            Some(now_unix + 30 + week.as_secs())
        );

        let mut after_fail = overdue;
        after_fail.on_automatic_outcome(RefreshStatus::Failed, t0, now_unix + 30);
        assert_eq!(after_fail.mode(), ScheduleMode::BackoffRetry);
        assert_eq!(after_fail.consecutive_failures(), 1);
        assert_eq!(after_fail.next_refresh_unix, Some(now_unix + 30 + 300));
    }
}
