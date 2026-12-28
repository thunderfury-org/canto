use std::path::Path;
use tracing::{error, info, warn};

use crate::config::source::SourceFetcher;
use crate::config::{NetworkSettings, RuntimeNetworkHints};
use crate::error::{CantoError, Result};
use crate::network::cnip::{LoadedCnIp, cn_ip_path, load_cn_ip, read_cn_ip_file};
use crate::network::host::{
    check_bridge_nf_tproxy_warning, check_fw4_syn_flood_warning, prepare_kernel_tproxy,
    resolve_dns_bypass_gids,
};
use crate::network::lan::{resolve_lan_cidrs, resolve_lan_ipv6_cidrs};
use crate::network::nftables::{NftablesManager, ResolvedNetworkAssets};
use crate::network::route::{setup_policy_routing, teardown_policy_routing};

pub const SING_BOX_TABLE: &str = "sing-box";

pub struct NetworkGuard {
    settings: NetworkSettings,
    assets: ResolvedNetworkAssets,
    initial_cnip: Option<LoadedCnIp>,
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

        let assets = ResolvedNetworkAssets {
            lan_ipv4: resolve_lan_cidrs(&settings.lan_cidrs)?,
            lan_ipv6: resolve_lan_ipv6_cidrs(&settings.lan_ipv6_cidrs)?,
            cnip,
            dns_bypass_gids: resolve_dns_bypass_gids(&settings.dns_bypass_gids),
            hints,
        };

        if let Some(warning) = check_fw4_syn_flood_warning(settings.fwmark) {
            warn!("{warning}");
        }
        if let Some(warning) = check_bridge_nf_tproxy_warning(settings.lan, settings.docker) {
            warn!("{warning}");
        }

        prepare_kernel_tproxy()?;

        info!("Initializing transparent proxy network rules");
        setup_policy_routing(settings.fwmark, settings.rule_priority)?;
        if let Err(e) = NftablesManager::new(&settings).with_assets(&assets).apply() {
            let _ = teardown_policy_routing(settings.fwmark);
            return Err(e);
        }

        Ok(Self {
            settings,
            assets,
            initial_cnip,
        })
    }

    pub fn initial_cnip(&self) -> Option<&LoadedCnIp> {
        self.initial_cnip.as_ref()
    }

    pub fn current_cnip(&self) -> &[String] {
        &self.assets.cnip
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
        if !self.settings.bypass_cn || self.assets.cnip == next_cnip {
            return Ok(false);
        }
        let mut next_assets = self.assets.clone();
        next_assets.cnip = next_cnip;
        NftablesManager::new(&self.settings)
            .with_assets(&next_assets)
            .apply()?;
        self.assets = next_assets;
        info!(
            "Refreshed nftables rules with {} updated CN CIDRs",
            self.assets.cnip.len()
        );
        Ok(true)
    }

    /// Generates the complete nftables ruleset string for inspection or dumping.
    pub fn dump_ruleset(
        settings: &NetworkSettings,
        work_dir: &Path,
        hints: &RuntimeNetworkHints,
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

        let assets = ResolvedNetworkAssets {
            lan_ipv4,
            lan_ipv6,
            cnip,
            dns_bypass_gids,
            hints: hints.clone(),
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
}
