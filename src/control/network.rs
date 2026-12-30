use tracing::debug;

use crate::config::RefreshStatus;
use crate::control::protocol::{
    GatewayLifecycleState, NetworkRefreshTriggerResponse, RefreshTrigger,
};
use crate::control::state::{GatewayControlHandle, NetworkInflightGuard, lock_unpoisoned};
use crate::error::{CantoError, Result};
use crate::time::format_unix_utc;

#[derive(Debug, Clone)]
pub struct NetworkRefreshOutcomeRecord {
    pub status: RefreshStatus,
    pub reason: String,
    pub updated_nft: bool,
    pub policy_route_repaired: bool,
    pub lan_ipv4_cidrs: Vec<String>,
    pub lan_ipv6_cidrs: Vec<String>,
}

impl GatewayControlHandle {
    pub fn set_network_capture_active(
        &self,
        enabled: bool,
        applied_ipv4: Vec<String>,
        applied_ipv6: Vec<String>,
        disabled_reason: Option<String>,
    ) {
        let mut inner = lock_unpoisoned(&self.inner);
        inner.network_disabled_reason = if enabled { None } else { disabled_reason };
        let net = &mut inner.snapshot.network;
        net.enabled = enabled;
        if enabled {
            net.applied_lan_ipv4_cidrs = applied_ipv4;
            net.applied_lan_ipv6_cidrs = applied_ipv6;
        } else {
            net.watcher_active = false;
            net.applied_lan_ipv4_cidrs.clear();
            net.applied_lan_ipv6_cidrs.clear();
        }
    }

    pub fn set_network_watcher_active(&self, active: bool) {
        lock_unpoisoned(&self.inner).snapshot.network.watcher_active = active;
    }

    pub fn set_network_applied_cidrs(&self, applied_ipv4: Vec<String>, applied_ipv6: Vec<String>) {
        let mut inner = lock_unpoisoned(&self.inner);
        inner.snapshot.network.applied_lan_ipv4_cidrs = applied_ipv4;
        inner.snapshot.network.applied_lan_ipv6_cidrs = applied_ipv6;
    }

    pub fn reset_network_standby(&self, disabled_reason: Option<String>) {
        self.set_network_capture_active(false, Vec::new(), Vec::new(), disabled_reason);
    }

    pub fn begin_auto_network_refresh(&self) -> Option<NetworkInflightGuard> {
        let mut inner = lock_unpoisoned(&self.inner);
        if inner.lifecycle_inflight.is_some()
            || inner.snapshot.lifecycle != GatewayLifecycleState::Running
            || !inner.snapshot.network.enabled
            || inner.network_inflight.is_some()
        {
            return None;
        }
        let (guard, _rx) = self.start_inflight::<NetworkRefreshTriggerResponse>(&mut inner, false);
        Some(guard)
    }

    /// Records network refresh observability.
    ///
    /// Keeps `LogRingBuffer` quiet for routine Netlink-triggered `unchanged` checks
    /// (logged at `debug` level only), while recording `applied`, `failed`, and `manual`
    /// refreshes in the memory ring buffer.
    pub fn record_network_outcome(
        &self,
        trigger: RefreshTrigger,
        record: &NetworkRefreshOutcomeRecord,
        now_unix: u64,
    ) {
        let timestamp = format_unix_utc(now_unix);
        {
            let mut inner = lock_unpoisoned(&self.inner);
            let net = &mut inner.snapshot.network;
            net.last_attempt_at = Some(timestamp.clone());
            net.last_trigger = Some(trigger);
            net.last_outcome = Some(record.status);
            net.last_reason = Some(record.reason.clone());
            net.last_nft_updated = record.updated_nft;
            net.last_policy_route_repaired = record.policy_route_repaired;
            if record.status.is_success() {
                net.last_success_at = Some(timestamp.clone());
                if !record.lan_ipv4_cidrs.is_empty() || record.updated_nft {
                    net.applied_lan_ipv4_cidrs = record.lan_ipv4_cidrs.clone();
                }
                if !record.lan_ipv6_cidrs.is_empty() || record.updated_nft {
                    net.applied_lan_ipv6_cidrs = record.lan_ipv6_cidrs.clone();
                }
            }
            if record.status == RefreshStatus::Applied {
                net.last_applied_at = Some(timestamp);
            }
        }

        let quiet_unchanged =
            trigger == RefreshTrigger::Netlink && record.status == RefreshStatus::Unchanged;
        if quiet_unchanged {
            debug!(
                "network refresh ({}, {}): {}",
                trigger.as_str(),
                record.status.as_str(),
                record.reason
            );
        } else {
            let level = if record.status.is_success() {
                "info"
            } else {
                "warn"
            };
            self.log_event(
                level,
                format!(
                    "network refresh ({}, {}): {}",
                    trigger.as_str(),
                    record.status.as_str(),
                    record.reason
                ),
            );
        }
    }

    /// Triggers or coalesces into an in-flight network topology refresh.
    ///
    /// Checks lifecycle state *before* capture enablement so standby always yields `Conflict`
    /// (HTTP 409) while running with capture disabled yields `Config` (HTTP 400).
    pub async fn refresh_network(&self, force: bool) -> Result<NetworkRefreshTriggerResponse> {
        {
            let inner = lock_unpoisoned(&self.inner);
            if inner.lifecycle_inflight.is_some() {
                return Err(CantoError::Conflict(
                    "a gateway lifecycle operation is in progress; cannot start network refresh"
                        .to_string(),
                ));
            }
            if inner.snapshot.lifecycle != GatewayLifecycleState::Running {
                return Err(CantoError::Conflict(format!(
                    "gateway is not running (state: {})",
                    inner.snapshot.lifecycle.as_str()
                )));
            }
            if !inner.snapshot.network.enabled {
                let reason = inner
                    .network_disabled_reason
                    .clone()
                    .unwrap_or_else(|| "network capture is disabled".to_string());
                return Err(CantoError::Config(format!(
                    "Network refresh is unavailable: {reason}"
                )));
            }
        }
        self.trigger_refresh::<NetworkRefreshTriggerResponse>(force)
            .await
    }
}
