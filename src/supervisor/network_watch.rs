use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::config::RefreshStatus;
use crate::control::{
    GatewayControlHandle, NetworkInflightGuard, NetworkRefreshOutcomeRecord,
    NetworkRefreshTriggerResponse, RefreshTrigger,
};
use crate::network::{
    NetlinkDebouncer, NetlinkRecvError, NetlinkWatcher, refresh_topology_snapshot,
};
use crate::supervisor::gateway_loop::RunningState;
use crate::time::now_unix_secs;

/// Manages the optional Linux Netlink watcher and debounce/suppression state
/// while gateway network capture is active.
pub(super) struct NetworkWatcherState {
    watcher: Option<NetlinkWatcher>,
    debouncer: NetlinkDebouncer,
    warned_unavailable: bool,
}

impl NetworkWatcherState {
    pub(super) fn start(apply_network: bool, handle: &GatewayControlHandle) -> Self {
        let mut state = Self {
            watcher: None,
            debouncer: NetlinkDebouncer::default(),
            warned_unavailable: false,
        };
        state.reconcile_active(apply_network, handle);
        state
    }

    pub(super) fn reconcile_active(&mut self, apply_network: bool, handle: &GatewayControlHandle) {
        if apply_network {
            if self.watcher.is_none() {
                match NetlinkWatcher::bind() {
                    Ok(watcher) => {
                        info!("Started in-process Netlink network topology watcher");
                        self.watcher = Some(watcher);
                        self.warned_unavailable = false;
                        handle.set_network_watcher_active(true);
                    }
                    Err(err) => {
                        if !self.warned_unavailable {
                            warn!(
                                "Netlink network watcher unavailable ({err}); continuing without automatic topology watching (manual/hotplug refresh remains available)"
                            );
                            self.warned_unavailable = true;
                        }
                        handle.set_network_watcher_active(false);
                    }
                }
            } else {
                handle.set_network_watcher_active(true);
            }
        } else {
            self.stop(handle);
        }
    }

    pub(super) fn stop(&mut self, handle: &GatewayControlHandle) {
        self.watcher = None;
        self.debouncer = NetlinkDebouncer::default();
        self.warned_unavailable = false;
        handle.set_network_watcher_active(false);
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.watcher.as_ref()?;
        self.debouncer.next_deadline()
    }

    pub(super) async fn recv_event(&self) -> std::result::Result<(), NetlinkRecvError> {
        match self.watcher.as_ref() {
            Some(watcher) => watcher.recv_event().await,
            None => std::future::pending().await,
        }
    }

    pub(super) fn handle_recv_result(
        &mut self,
        res: std::result::Result<(), NetlinkRecvError>,
        now: Instant,
        handle: &GatewayControlHandle,
    ) {
        match res {
            Ok(()) => self.debouncer.on_event(now),
            Err(NetlinkRecvError::Overflow) => {
                debug!("Netlink socket overflow (ENOBUFS); scheduling reconciliation");
                self.debouncer.on_event(now);
            }
            Err(NetlinkRecvError::Fatal) => {
                warn!(
                    "Netlink network watcher encountered fatal error; disabling automatic watching"
                );
                self.watcher = None;
                self.debouncer = NetlinkDebouncer::default();
                handle.set_network_watcher_active(false);
            }
        }
    }

    pub(super) fn take_if_due(&mut self, now: Instant) -> bool {
        self.debouncer.take_if_due(now)
    }

    pub(super) fn suppress_after_mutation(&mut self, now: Instant) {
        self.debouncer.suppress_from(now);
        if let Some(watcher) = self.watcher.as_ref() {
            watcher.drain_pending();
        }
    }
}

pub(super) fn network_disabled_reason(no_network: bool) -> String {
    if no_network {
        "network capture disabled (--no-network)".to_string()
    } else {
        "network.enabled is false".to_string()
    }
}

pub(super) fn sync_network_after_reconfigure(
    state: &mut RunningState,
    no_network: bool,
    handle: &GatewayControlHandle,
) {
    if state.apply_network
        && let Some(net_guard) = state.network_guard.as_ref()
    {
        handle.set_network_capture_active(
            true,
            net_guard.current_lan_ipv4().to_vec(),
            net_guard.current_lan_ipv6().to_vec(),
            None,
        );
    } else {
        handle.set_network_capture_active(
            false,
            Vec::new(),
            Vec::new(),
            Some(network_disabled_reason(no_network)),
        );
    }
    state
        .network_watcher
        .reconcile_active(state.apply_network, handle);
    state
        .network_watcher
        .suppress_after_mutation(Instant::now());
}

/// Executes a network topology & policy-routing refresh on the blocking pool so
/// Tokio async workers stay responsive to `SIGINT`/`SIGTERM` cancellation.
pub(super) async fn execute_network_refresh_for_state(
    state: &mut RunningState,
    trigger: RefreshTrigger,
    force: bool,
    guard: NetworkInflightGuard,
    handle: &GatewayControlHandle,
    no_network: bool,
) {
    let Some(snapshot) = state.network_guard.as_ref().map(|g| g.topology_snapshot()) else {
        let reason = network_disabled_reason(no_network);
        let record = NetworkRefreshOutcomeRecord {
            status: RefreshStatus::Failed,
            reason: format!("Network refresh unavailable: {reason}"),
            updated_nft: false,
            policy_route_repaired: false,
            lan_ipv4_cidrs: Vec::new(),
            lan_ipv6_cidrs: Vec::new(),
        };
        handle.record_network_outcome(trigger, &record, now_unix_secs());
        guard.complete(Ok(NetworkRefreshTriggerResponse {
            status: RefreshStatus::Failed,
            message: record.reason,
            updated_nft: false,
            policy_route_repaired: false,
            lan_ipv4_cidrs: Vec::new(),
            lan_ipv6_cidrs: Vec::new(),
        }));
        return;
    };

    let current_ipv4 = snapshot.assets.lan_ipv4.clone();
    let current_ipv6 = snapshot.assets.lan_ipv6.clone();

    let result =
        tokio::task::spawn_blocking(move || refresh_topology_snapshot(&snapshot, force)).await;

    let response = match result {
        Ok(Ok(outcome)) => {
            if let Some(next_assets) = outcome.updated_assets
                && let Some(net_guard) = state.network_guard.as_mut()
            {
                net_guard.commit_topology_assets(next_assets);
            }
            if outcome.report.updated_nft || outcome.report.policy_route_repaired {
                state
                    .network_watcher
                    .suppress_after_mutation(Instant::now());
            }
            let status = if outcome.report.updated_nft || outcome.report.policy_route_repaired {
                RefreshStatus::Applied
            } else {
                RefreshStatus::Unchanged
            };
            let record = NetworkRefreshOutcomeRecord {
                status,
                reason: outcome.report.message.clone(),
                updated_nft: outcome.report.updated_nft,
                policy_route_repaired: outcome.report.policy_route_repaired,
                lan_ipv4_cidrs: outcome.report.lan_ipv4_cidrs.clone(),
                lan_ipv6_cidrs: outcome.report.lan_ipv6_cidrs.clone(),
            };
            handle.record_network_outcome(trigger, &record, now_unix_secs());
            NetworkRefreshTriggerResponse {
                status,
                message: outcome.report.message,
                updated_nft: outcome.report.updated_nft,
                policy_route_repaired: outcome.report.policy_route_repaired,
                lan_ipv4_cidrs: outcome.report.lan_ipv4_cidrs,
                lan_ipv6_cidrs: outcome.report.lan_ipv6_cidrs,
            }
        }
        Ok(Err(err)) => {
            let reason =
                format!("Network refresh failed (kept current rules and sing-box running): {err}");
            warn!("{reason}");
            let record = NetworkRefreshOutcomeRecord {
                status: RefreshStatus::Failed,
                reason: reason.clone(),
                updated_nft: false,
                policy_route_repaired: false,
                lan_ipv4_cidrs: current_ipv4.clone(),
                lan_ipv6_cidrs: current_ipv6.clone(),
            };
            handle.record_network_outcome(trigger, &record, now_unix_secs());
            NetworkRefreshTriggerResponse {
                status: RefreshStatus::Failed,
                message: reason,
                updated_nft: false,
                policy_route_repaired: false,
                lan_ipv4_cidrs: current_ipv4,
                lan_ipv6_cidrs: current_ipv6,
            }
        }
        Err(join_err) => {
            let reason = format!("Network refresh task panicked: {join_err}");
            warn!("{reason}");
            let record = NetworkRefreshOutcomeRecord {
                status: RefreshStatus::Failed,
                reason: reason.clone(),
                updated_nft: false,
                policy_route_repaired: false,
                lan_ipv4_cidrs: current_ipv4.clone(),
                lan_ipv6_cidrs: current_ipv6.clone(),
            };
            handle.record_network_outcome(trigger, &record, now_unix_secs());
            NetworkRefreshTriggerResponse {
                status: RefreshStatus::Failed,
                message: reason,
                updated_nft: false,
                policy_route_repaired: false,
                lan_ipv4_cidrs: current_ipv4,
                lan_ipv6_cidrs: current_ipv6,
            }
        }
    };

    guard.complete(Ok(response));
}
