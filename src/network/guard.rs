use std::path::Path;
use tracing::{error, info, warn};

use crate::config::source::SourceFetcher;
use crate::config::{
    Ipv6Policy, NetworkSettings, RuntimeNetworkHints, WebSettings, parse_listen_port,
};
use crate::error::{CantoError, Result};
use crate::network::cnip::{
    LoadedCnIp, cn_ip_content_hash, cn_ip_path, load_cn_ip, read_cn_ip_file,
};
use crate::network::cnip_v6::{cn_ipv6_path, load_cn_ipv6, read_cn_ipv6_file};
use crate::network::host::{
    check_bridge_nf_tproxy_warning, check_fw4_syn_flood_warning, check_ipv6_forwarding_warning,
    prepare_kernel_tproxy, resolve_dns_bypass_gids,
};
use crate::network::lan::{
    cidr_sets_equal, resolve_lan_cidrs, resolve_lan_cidrs_strict, resolve_lan_ipv6_cidrs,
    resolve_lan_ipv6_cidrs_strict,
};
use crate::network::nftables::{NftablesManager, ResolvedNetworkAssets};
use crate::network::route::{
    check_policy_routing, remove_policy_rules, setup_ipv6_policy_routing, setup_policy_routing,
    teardown_ipv6_policy_routing, teardown_policy_routing,
};
use crate::time::now_unix_secs;

pub const SING_BOX_TABLE: &str = "sing-box";

/// Returns the Web TCP port to guard in `input_protect` when Web UI is enabled
/// and `wan_access` is `false`.
pub fn protected_web_port(web: &WebSettings) -> Option<u16> {
    if web.enabled && !web.wan_access {
        parse_listen_port(&web.listen).ok()
    } else {
        None
    }
}

pub struct NetworkReconfigureInput<'a> {
    pub settings: NetworkSettings,
    pub work_dir: &'a Path,
    pub hints: RuntimeNetworkHints,
    pub web_port: Option<u16>,
}

/// Result of a live network topology and policy-routing self-check/refresh pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkTopologyRefreshReport {
    pub updated_nft: bool,
    pub policy_route_repaired: bool,
    pub lan_ipv4_cidrs: Vec<String>,
    pub lan_ipv6_cidrs: Vec<String>,
    pub message: String,
}

/// Snapshot of a `NetworkGuard`'s enforced state that can be refreshed inside
/// `tokio::task::spawn_blocking` without moving `NetworkGuard` (and its `Drop`) out of `RunningState`.
#[derive(Debug, Clone)]
pub struct NetworkTopologySnapshot {
    pub settings: NetworkSettings,
    pub assets: ResolvedNetworkAssets,
}

/// Outcome returned by `refresh_topology_snapshot` for committing back into `NetworkGuard`.
#[derive(Debug, Clone)]
pub struct NetworkTopologyApplyOutcome {
    pub report: NetworkTopologyRefreshReport,
    pub updated_assets: Option<ResolvedNetworkAssets>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopologyRefreshPlan {
    pub ipv4_changed: bool,
    pub ipv6_changed: bool,
    pub need_nft_apply: bool,
    pub need_route_repair: bool,
}

/// Computes minimal nftables and policy-routing actions for a topology refresh pass.
pub fn plan_topology_refresh(
    current_ipv4: &[String],
    next_ipv4: &[String],
    current_ipv6: &[String],
    next_ipv6: &[String],
    table_exists: bool,
    policy_route_intact: bool,
    force: bool,
) -> TopologyRefreshPlan {
    let ipv4_changed = !cidr_sets_equal(current_ipv4, next_ipv4);
    let ipv6_changed = !cidr_sets_equal(current_ipv6, next_ipv6);
    let need_nft_apply = force || ipv4_changed || ipv6_changed || !table_exists;
    let need_route_repair = force || !policy_route_intact;
    TopologyRefreshPlan {
        ipv4_changed,
        ipv6_changed,
        need_nft_apply,
        need_route_repair,
    }
}

/// Error returned by `refresh_topology_snapshot`, preserving whether policy routing
/// was already repaired before a subsequent failure (e.g. `nft -f -`).
#[derive(Debug)]
pub struct TopologyRefreshFailure {
    pub error: CantoError,
    pub policy_route_repaired: bool,
}

/// Executes a strict live network topology check and repairs policy routing / `table inet canto`
/// as needed without writing to disk or restarting `sing-box`.
pub fn refresh_topology_snapshot(
    snapshot: &NetworkTopologySnapshot,
    force: bool,
) -> std::result::Result<NetworkTopologyApplyOutcome, TopologyRefreshFailure> {
    let fail = |error, policy_route_repaired| TopologyRefreshFailure {
        error,
        policy_route_repaired,
    };
    let next_ipv4 =
        resolve_lan_cidrs_strict(&snapshot.settings.lan_cidrs).map_err(|e| fail(e, false))?;
    let next_ipv6 = resolve_lan_ipv6_cidrs_strict(&snapshot.settings.lan_ipv6_cidrs)
        .map_err(|e| fail(e, false))?;
    let ipv6_tproxy = snapshot.settings.ipv6 == Ipv6Policy::Tproxy;
    let table_exists = NftablesManager::table_exists().map_err(|e| fail(e, false))?;
    let policy_intact = check_policy_routing(
        snapshot.settings.fwmark,
        snapshot.settings.rule_priority,
        ipv6_tproxy,
    )
    .map_err(|e| fail(e, false))?;

    let plan = plan_topology_refresh(
        &snapshot.assets.lan_ipv4,
        &next_ipv4,
        &snapshot.assets.lan_ipv6,
        &next_ipv6,
        table_exists,
        policy_intact,
        force,
    );

    if !plan.need_nft_apply && !plan.need_route_repair {
        return Ok(NetworkTopologyApplyOutcome {
            report: NetworkTopologyRefreshReport {
                updated_nft: false,
                policy_route_repaired: false,
                lan_ipv4_cidrs: snapshot.assets.lan_ipv4.clone(),
                lan_ipv6_cidrs: snapshot.assets.lan_ipv6.clone(),
                message: "Network topology, table inet canto, and policy routing unchanged"
                    .to_string(),
            },
            updated_assets: None,
        });
    }

    let mut policy_route_repaired = false;
    if plan.need_route_repair {
        setup_policy_routing(
            snapshot.settings.fwmark,
            snapshot.settings.rule_priority,
            ipv6_tproxy,
        )
        .map_err(|e| fail(e, false))?;
        policy_route_repaired = true;
    }

    let mut updated_assets = None;
    let mut updated_nft = false;
    let mut active_ipv4 = snapshot.assets.lan_ipv4.clone();
    let mut active_ipv6 = snapshot.assets.lan_ipv6.clone();

    if plan.need_nft_apply {
        let mut next_assets = snapshot.assets.clone();
        next_assets.lan_ipv4 = next_ipv4;
        next_assets.lan_ipv6 = next_ipv6;
        NftablesManager::new(&snapshot.settings)
            .with_assets(&next_assets)
            .apply()
            .map_err(|e| fail(e, policy_route_repaired))?;
        active_ipv4 = next_assets.lan_ipv4.clone();
        active_ipv6 = next_assets.lan_ipv6.clone();
        updated_assets = Some(next_assets);
        updated_nft = true;
    }

    let mut reasons = Vec::new();
    if force {
        reasons.push("forced refresh");
    } else {
        if plan.ipv4_changed {
            reasons.push("LAN IPv4 CIDRs changed");
        }
        if plan.ipv6_changed {
            reasons.push("LAN IPv6 CIDRs changed");
        }
        if !table_exists {
            reasons.push("table inet canto was missing");
        }
        if !policy_intact {
            reasons.push("table 167 policy routing repaired");
        }
    }
    let message = format!(
        "Network rules refreshed ({}; nft_updated={updated_nft}, policy_route_repaired={policy_route_repaired})",
        reasons.join(", ")
    );

    Ok(NetworkTopologyApplyOutcome {
        report: NetworkTopologyRefreshReport {
            updated_nft,
            policy_route_repaired,
            lan_ipv4_cidrs: active_ipv4,
            lan_ipv6_cidrs: active_ipv6,
            message,
        },
        updated_assets,
    })
}

pub struct NetworkGuard {
    settings: NetworkSettings,
    assets: ResolvedNetworkAssets,
    initial_cnip: Option<LoadedCnIp>,
    initial_cnip_ipv6: Option<LoadedCnIp>,
}

impl NetworkGuard {
    /// Starts transparent proxy network capture asynchronously:
    /// loads assets (CN IP list, LAN IPv4/IPv6 CIDRs, DNS bypass GIDs), prepares kernel tproxy,
    /// checks OpenWrt fw4 syn_flood and br_netfilter risks, configures policy routing table 167,
    /// and applies nftables rules atomically.
    pub async fn start(
        settings: NetworkSettings,
        work_dir: &Path,
        hints: RuntimeNetworkHints,
        fetcher: &impl SourceFetcher,
    ) -> Result<Self> {
        Self::start_with_web_port(settings, work_dir, hints, None, fetcher).await
    }

    pub async fn start_with_web_port(
        settings: NetworkSettings,
        work_dir: &Path,
        hints: RuntimeNetworkHints,
        web_port: Option<u16>,
        fetcher: &impl SourceFetcher,
    ) -> Result<Self> {
        settings.validate()?;
        let initial_cnip = if settings.bypass_cn {
            Some(load_cn_ip(work_dir, &settings.cn_ip_urls, fetcher).await?)
        } else {
            None
        };
        let cnip = initial_cnip
            .as_ref()
            .map(|loaded| loaded.cidrs.clone())
            .unwrap_or_default();

        if settings.bypass_cn && cnip.is_empty() {
            return Err(CantoError::Config(
                "network.bypass_cn is true but cn_ip.txt has no IPv4 CIDRs".to_string(),
            ));
        }

        let cn_ipv6_active = settings.bypass_cn && settings.ipv6 != Ipv6Policy::Passthrough;
        let initial_cnip_ipv6 = if cn_ipv6_active {
            Some(load_cn_ipv6(work_dir, &settings.cn_ipv6_urls, fetcher).await?)
        } else {
            None
        };
        let cnip_ipv6 = initial_cnip_ipv6
            .as_ref()
            .map(|loaded| loaded.cidrs.clone())
            .unwrap_or_default();

        if cn_ipv6_active && cnip_ipv6.is_empty() {
            return Err(CantoError::Config(
                "network.bypass_cn is true with active IPv6 policy but cn_ipv6.txt has no IPv6 CIDRs"
                    .to_string(),
            ));
        }

        let assets = ResolvedNetworkAssets {
            lan_ipv4: resolve_lan_cidrs(&settings.lan_cidrs)?,
            lan_ipv6: resolve_lan_ipv6_cidrs(&settings.lan_ipv6_cidrs)?,
            cnip,
            cnip_ipv6,
            dns_bypass_gids: resolve_dns_bypass_gids(&settings.dns_bypass_gids),
            hints,
            web_port,
        };

        if let Some(warning) = check_fw4_syn_flood_warning(settings.fwmark) {
            warn!("{warning}");
        }
        if let Some(warning) =
            check_bridge_nf_tproxy_warning(settings.lan, settings.docker, settings.ipv6)
        {
            warn!("{warning}");
        }
        if let Some(warning) =
            check_ipv6_forwarding_warning(settings.ipv6, settings.lan, settings.docker)
        {
            warn!("{warning}");
        }

        prepare_kernel_tproxy()?;

        let ipv6_tproxy = settings.ipv6 == Ipv6Policy::Tproxy;
        info!("Initializing transparent proxy network rules");
        setup_policy_routing(settings.fwmark, settings.rule_priority, ipv6_tproxy)?;
        if let Err(e) = NftablesManager::new(&settings).with_assets(&assets).apply() {
            let _ = teardown_policy_routing(settings.fwmark);
            return Err(e);
        }

        Ok(Self {
            settings,
            assets,
            initial_cnip,
            initial_cnip_ipv6,
        })
    }

    pub fn current_hints(&self) -> &RuntimeNetworkHints {
        &self.assets.hints
    }

    pub fn current_lan_ipv4(&self) -> &[String] {
        &self.assets.lan_ipv4
    }

    pub fn current_lan_ipv6(&self) -> &[String] {
        &self.assets.lan_ipv6
    }

    pub fn topology_snapshot(&self) -> NetworkTopologySnapshot {
        NetworkTopologySnapshot {
            settings: self.settings.clone(),
            assets: self.assets.clone(),
        }
    }

    pub fn commit_topology_assets(&mut self, next_assets: ResolvedNetworkAssets) {
        self.assets = next_assets;
    }

    /// Atomically reconfigures policy routing and `table inet canto` for updated
    /// `NetworkSettings`, runtime hints, or protected Web port, rolling back to the
    /// prior policy route if applying the new ruleset fails.
    pub async fn reconfigure(
        &mut self,
        input: NetworkReconfigureInput<'_>,
        fetcher: &impl SourceFetcher,
    ) -> Result<()> {
        input.settings.validate()?;
        let (next_cnip, loaded_cnip) = if input.settings.bypass_cn {
            let urls_changed = self.settings.cn_ip_urls != input.settings.cn_ip_urls;
            if !self.settings.bypass_cn || self.assets.cnip.is_empty() || urls_changed {
                let loaded =
                    load_cn_ip(input.work_dir, &input.settings.cn_ip_urls, fetcher).await?;
                let cidrs = loaded.cidrs.clone();
                if cidrs.is_empty() {
                    return Err(CantoError::Config(
                        "network.bypass_cn is true but cn_ip.txt has no IPv4 CIDRs".to_string(),
                    ));
                }
                (cidrs, Some(loaded))
            } else {
                (self.assets.cnip.clone(), None)
            }
        } else {
            (Vec::new(), None)
        };

        let prev_cn_ipv6_active =
            self.settings.bypass_cn && self.settings.ipv6 != Ipv6Policy::Passthrough;
        let next_cn_ipv6_active =
            input.settings.bypass_cn && input.settings.ipv6 != Ipv6Policy::Passthrough;
        let (next_cnip_v6, loaded_cnip_v6) = if next_cn_ipv6_active {
            let urls_changed = self.settings.cn_ipv6_urls != input.settings.cn_ipv6_urls;
            if !prev_cn_ipv6_active || self.assets.cnip_ipv6.is_empty() || urls_changed {
                let loaded =
                    load_cn_ipv6(input.work_dir, &input.settings.cn_ipv6_urls, fetcher).await?;
                let cidrs = loaded.cidrs.clone();
                if cidrs.is_empty() {
                    return Err(CantoError::Config(
                        "network.bypass_cn is true with active IPv6 policy but cn_ipv6.txt has no IPv6 CIDRs"
                            .to_string(),
                    ));
                }
                (cidrs, Some(loaded))
            } else {
                (self.assets.cnip_ipv6.clone(), None)
            }
        } else {
            (Vec::new(), None)
        };

        let next_assets = ResolvedNetworkAssets {
            lan_ipv4: resolve_lan_cidrs(&input.settings.lan_cidrs)?,
            lan_ipv6: resolve_lan_ipv6_cidrs(&input.settings.lan_ipv6_cidrs)?,
            cnip: next_cnip,
            cnip_ipv6: next_cnip_v6,
            dns_bypass_gids: resolve_dns_bypass_gids(&input.settings.dns_bypass_gids),
            hints: input.hints,
            web_port: input.web_port,
        };

        let old_fwmark = self.settings.fwmark;
        let old_priority = self.settings.rule_priority;
        let old_ipv6_tproxy = self.settings.ipv6 == Ipv6Policy::Tproxy;
        let next_ipv6_tproxy = input.settings.ipv6 == Ipv6Policy::Tproxy;
        let fwmark_changed = old_fwmark != input.settings.fwmark;
        let priority_changed = old_priority != input.settings.rule_priority;
        let ipv6_tproxy_enabled = !old_ipv6_tproxy && next_ipv6_tproxy;
        let ipv6_tproxy_disabled = old_ipv6_tproxy && !next_ipv6_tproxy;

        if fwmark_changed || priority_changed {
            if let Err(err) = setup_policy_routing(
                input.settings.fwmark,
                input.settings.rule_priority,
                next_ipv6_tproxy,
            ) {
                if !fwmark_changed {
                    if ipv6_tproxy_enabled {
                        teardown_ipv6_policy_routing(old_fwmark);
                    }
                    let _ = setup_policy_routing(old_fwmark, old_priority, old_ipv6_tproxy);
                } else if ipv6_tproxy_enabled {
                    teardown_ipv6_policy_routing(input.settings.fwmark);
                }
                return Err(err);
            }
        } else if ipv6_tproxy_enabled {
            // Only install IPv6 table 167 routing so live IPv4 rules are never disturbed
            // even if IPv6 setup fails on an IPv6-disabled host.
            setup_ipv6_policy_routing(input.settings.fwmark, input.settings.rule_priority)?;
        }

        if let Err(err) = NftablesManager::new(&input.settings)
            .with_assets(&next_assets)
            .apply()
        {
            if fwmark_changed {
                remove_policy_rules(input.settings.fwmark);
                if ipv6_tproxy_enabled {
                    teardown_ipv6_policy_routing(input.settings.fwmark);
                }
            } else if priority_changed {
                if ipv6_tproxy_enabled {
                    teardown_ipv6_policy_routing(old_fwmark);
                }
                let _ = setup_policy_routing(old_fwmark, old_priority, old_ipv6_tproxy);
            } else if ipv6_tproxy_enabled {
                teardown_ipv6_policy_routing(old_fwmark);
            }
            return Err(err);
        }

        if fwmark_changed {
            remove_policy_rules(old_fwmark);
        }
        if ipv6_tproxy_disabled {
            teardown_ipv6_policy_routing(old_fwmark);
        }

        self.settings = input.settings;
        self.assets = next_assets;
        if !self.settings.bypass_cn {
            self.initial_cnip = None;
        } else if let Some(loaded) = loaded_cnip {
            self.initial_cnip = Some(loaded);
        }
        if !next_cn_ipv6_active {
            self.initial_cnip_ipv6 = None;
        } else if let Some(loaded) = loaded_cnip_v6 {
            self.initial_cnip_ipv6 = Some(loaded);
        }
        info!("Reconfigured transparent proxy network rules");
        Ok(())
    }

    pub fn initial_cnip(&self) -> Option<&LoadedCnIp> {
        self.initial_cnip.as_ref()
    }

    pub fn initial_cnip_ipv6(&self) -> Option<&LoadedCnIp> {
        self.initial_cnip_ipv6.as_ref()
    }

    pub fn current_cnip(&self) -> &[String] {
        &self.assets.cnip
    }

    pub fn current_cnip_ipv6(&self) -> &[String] {
        &self.assets.cnip_ipv6
    }

    /// Atomically refreshes `table inet canto` if FakeIP ranges or `clash_api` port changed.
    pub fn refresh_hints(&mut self, next_hints: RuntimeNetworkHints) -> Result<bool> {
        if self.assets.hints == next_hints {
            return Ok(false);
        }
        let mut next_assets = self.assets.clone();
        next_assets.hints = next_hints;
        NftablesManager::new(&self.settings)
            .with_assets(&next_assets)
            .apply()?;
        self.assets = next_assets;
        info!("Refreshed nftables rules for updated runtime config hints");
        Ok(true)
    }

    /// Atomically refreshes `table inet canto` if `cn_ip.txt` CIDRs changed.
    pub fn refresh_cnip(&mut self, next_cnip: Vec<String>) -> Result<bool> {
        self.refresh_cnip_dual(Some(next_cnip), None)
    }

    /// Atomically refreshes `table inet canto` in a single `nft -f -` transaction when
    /// `cn_ip.txt` and/or `cn_ipv6.txt` CIDRs changed.
    pub fn refresh_cnip_dual(
        &mut self,
        next_v4: Option<Vec<String>>,
        next_v6: Option<Vec<String>>,
    ) -> Result<bool> {
        let v4_changed = self.settings.bypass_cn
            && next_v4
                .as_ref()
                .is_some_and(|cidrs| *cidrs != self.assets.cnip);
        let v6_active = self.settings.bypass_cn && self.settings.ipv6 != Ipv6Policy::Passthrough;
        let v6_changed = v6_active
            && next_v6
                .as_ref()
                .is_some_and(|cidrs| *cidrs != self.assets.cnip_ipv6);
        if !v4_changed && !v6_changed {
            return Ok(false);
        }
        let mut next_assets = self.assets.clone();
        if v4_changed && let Some(cidrs) = next_v4 {
            next_assets.cnip = cidrs;
        }
        if v6_changed && let Some(cidrs) = next_v6 {
            next_assets.cnip_ipv6 = cidrs;
        }
        NftablesManager::new(&self.settings)
            .with_assets(&next_assets)
            .apply()?;
        self.assets = next_assets;
        let now = now_unix_secs();
        if v4_changed {
            update_loaded_cnip_slot(&mut self.initial_cnip, &self.assets.cnip, now);
        }
        if v6_changed {
            update_loaded_cnip_slot(&mut self.initial_cnip_ipv6, &self.assets.cnip_ipv6, now);
        }
        info!(
            "Refreshed nftables rules with updated CN CIDRs (ipv4={}, ipv6={})",
            self.assets.cnip.len(),
            self.assets.cnip_ipv6.len()
        );
        Ok(true)
    }

    /// Generates the complete nftables ruleset string for inspection or dumping.
    pub fn dump_ruleset(
        settings: &NetworkSettings,
        work_dir: &Path,
        hints: &RuntimeNetworkHints,
    ) -> Result<String> {
        Self::dump_ruleset_with_web_port(settings, work_dir, hints, None)
    }

    pub fn dump_ruleset_with_web_port(
        settings: &NetworkSettings,
        work_dir: &Path,
        hints: &RuntimeNetworkHints,
        web_port: Option<u16>,
    ) -> Result<String> {
        settings.validate()?;
        let lan_ipv4 = resolve_lan_cidrs(&settings.lan_cidrs)?;
        let lan_ipv6 = resolve_lan_ipv6_cidrs(&settings.lan_ipv6_cidrs)?;
        let dns_bypass_gids = resolve_dns_bypass_gids(&settings.dns_bypass_gids);
        info!("LAN CIDRs: {}", lan_ipv4.join(", "));
        info!("LAN IPv6 CIDRs: {}", lan_ipv6.join(", "));

        let cnip = match read_cn_ip_file(work_dir) {
            Ok(Some(cidrs)) => {
                info!(
                    "CN CIDRs: {} prefixes from {}",
                    cidrs.len(),
                    cn_ip_path(work_dir).display()
                );
                cidrs
            }
            Ok(None) => {
                if settings.bypass_cn {
                    warn!(
                        "bypass_cn is true but {} is missing; dump omits set cnip",
                        cn_ip_path(work_dir).display()
                    );
                }
                Vec::new()
            }
            Err(e) => return Err(e),
        };

        let cnip_ipv6 = if settings.bypass_cn && settings.ipv6 != Ipv6Policy::Passthrough {
            match read_cn_ipv6_file(work_dir) {
                Ok(Some(cidrs)) => {
                    info!(
                        "CN IPv6 CIDRs: {} prefixes from {}",
                        cidrs.len(),
                        cn_ipv6_path(work_dir).display()
                    );
                    cidrs
                }
                Ok(None) => {
                    warn!(
                        "bypass_cn is true with ipv6={} but {} is missing; dump omits set cnip_ipv6",
                        settings.ipv6.as_str(),
                        cn_ipv6_path(work_dir).display()
                    );
                    Vec::new()
                }
                Err(e) => return Err(e),
            }
        } else {
            Vec::new()
        };

        let assets = ResolvedNetworkAssets {
            lan_ipv4,
            lan_ipv6,
            cnip,
            cnip_ipv6,
            dns_bypass_gids,
            hints: hints.clone(),
            web_port,
        };
        Ok(NftablesManager::new(settings).with_assets(&assets).dump())
    }

    /// Manually triggers teardown of all network rules and policy routing.
    pub fn teardown_manual(settings: &NetworkSettings) -> Result<()> {
        info!("Flushing transparent proxy network rules and route policies");
        leftover_cleanup(settings);
        Ok(())
    }
}

fn update_loaded_cnip_slot(slot: &mut Option<LoadedCnIp>, cidrs: &[String], now: u64) {
    let content_hash = cn_ip_content_hash(cidrs);
    match slot.as_mut() {
        Some(loaded) => {
            loaded.cidrs = cidrs.to_vec();
            loaded.content_hash = content_hash;
            loaded.updated_at_unix = Some(now);
            loaded.downloaded_on_startup = false;
            loaded.startup_note = None;
        }
        None => {
            *slot = Some(LoadedCnIp {
                cidrs: cidrs.to_vec(),
                content_hash,
                active_source_url: None,
                updated_at_unix: Some(now),
                downloaded_on_startup: false,
                startup_note: None,
            });
        }
    }
}

fn leftover_cleanup(settings: &NetworkSettings) {
    let nft = NftablesManager::new(settings);

    if let Err(e) = nft.flush() {
        error!("Error flushing nftables: {e}");
    }
    if let Err(e) = teardown_policy_routing(settings.fwmark) {
        error!("Error tearing down routes: {e}");
    }
    delete_sing_box_table();
}

fn delete_sing_box_table() {
    #[cfg(target_os = "linux")]
    {
        let output = std::process::Command::new("nft")
            .args(["delete", "table", "inet", SING_BOX_TABLE])
            .output();
        match output {
            Ok(out) if out.status.success() => {
                info!("Removed leftover nftables table inet {SING_BOX_TABLE}");
            }
            _ => {}
        }
    }
}

impl Drop for NetworkGuard {
    fn drop(&mut self) {
        info!("NetworkGuard dropped: Restoring default system routing and firewall");
        leftover_cleanup(&self.settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dump_ruleset_validates_network_settings() {
        let dir = std::env::temp_dir();
        let hints = RuntimeNetworkHints::default();

        let bad_docker = NetworkSettings {
            docker_cidrs: vec!["not-a-cidr".to_string()],
            ..NetworkSettings::default()
        };
        assert!(
            NetworkGuard::dump_ruleset(&bad_docker, &dir, &hints)
                .unwrap_err()
                .to_string()
                .contains("docker_cidrs")
        );

        let same_marks = NetworkSettings {
            fwmark: 42,
            routing_mark: 42,
            ..NetworkSettings::default()
        };
        assert!(
            NetworkGuard::dump_ruleset(&same_marks, &dir, &hints)
                .unwrap_err()
                .to_string()
                .contains("must be different")
        );

        let bad_priority = NetworkSettings {
            rule_priority: 1,
            ..NetworkSettings::default()
        };
        assert!(
            NetworkGuard::dump_ruleset(&bad_priority, &dir, &hints)
                .unwrap_err()
                .to_string()
                .contains("rule_priority")
        );
    }

    #[test]
    fn test_plan_topology_refresh_covers_all_triggers() {
        let v4 = vec!["192.168.1.0/24".to_string(), "10.0.0.0/24".to_string()];
        let v4_reordered = vec!["10.0.0.0/24".to_string(), "192.168.1.0/24".to_string()];
        let v6 = vec![
            "fe80::/10".to_string(),
            "fc00::/7".to_string(),
            "2408:0826:0000::/64".to_string(),
        ];
        let v6_canonical = vec![
            "fe80::/10".to_string(),
            "fc00::/7".to_string(),
            "2408:826::/64".to_string(),
        ];
        let v6_rotated = vec![
            "fe80::/10".to_string(),
            "fc00::/7".to_string(),
            "2408:9999::/64".to_string(),
        ];

        // Intact + canonical equal -> no-op
        let noop = plan_topology_refresh(&v4, &v4_reordered, &v6, &v6_canonical, true, true, false);
        assert_eq!(
            noop,
            TopologyRefreshPlan {
                ipv4_changed: false,
                ipv6_changed: false,
                need_nft_apply: false,
                need_route_repair: false,
            }
        );

        // IPv6 prefix rotated -> rebuild nft only, leave policy routing untouched
        let rotated = plan_topology_refresh(&v4, &v4, &v6, &v6_rotated, true, true, false);
        assert!(rotated.ipv6_changed);
        assert!(rotated.need_nft_apply);
        assert!(!rotated.need_route_repair);

        // Table missing externally -> rebuild nft even with identical CIDRs
        let missing_table = plan_topology_refresh(&v4, &v4, &v6, &v6, false, true, false);
        assert!(missing_table.need_nft_apply);
        assert!(!missing_table.need_route_repair);

        // Policy route drifted -> repair policy routing without rewriting nft
        let drifted_route = plan_topology_refresh(&v4, &v4, &v6, &v6, true, false, false);
        assert!(!drifted_route.need_nft_apply);
        assert!(drifted_route.need_route_repair);

        // Force -> both unconditionally
        let forced = plan_topology_refresh(&v4, &v4, &v6, &v6, true, true, true);
        assert!(forced.need_nft_apply);
        assert!(forced.need_route_repair);
    }
}
