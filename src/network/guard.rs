use std::path::Path;
use tracing::{error, info, warn};

use crate::config::source::SourceFetcher;
use crate::config::{NetworkSettings, RuntimeNetworkHints};
use crate::error::{CantoError, Result};
use crate::network::cnip::{cn_ip_path, load_cn_ip, read_cn_ip_file};
use crate::network::host::{
    check_fw4_syn_flood_warning, prepare_kernel_tproxy, resolve_dns_bypass_gids,
    setup_policy_routing, teardown_policy_routing,
};
use crate::network::lan::{resolve_lan_cidrs, resolve_lan_ipv6_cidrs};
use crate::network::nftables::NftablesManager;

pub const SING_BOX_TABLE: &str = "sing-box";

pub struct NetworkGuard {
    settings: NetworkSettings,
    cnip: Vec<String>,
    hints: RuntimeNetworkHints,
    lan_ipv6_cidrs: Vec<String>,
    dns_bypass_gids: Vec<u32>,
}

impl NetworkGuard {
    /// Starts transparent proxy network capture asynchronously:
    /// loads assets (CN IP list, LAN IPv4/IPv6 CIDRs, DNS bypass GIDs), prepares kernel tproxy,
    /// checks OpenWrt fw4 syn_flood risk, configures policy routing table 167, and applies
    /// nftables rules atomically.
    pub async fn start(
        mut settings: NetworkSettings,
        work_dir: &Path,
        hints: RuntimeNetworkHints,
        fetcher: &impl SourceFetcher,
    ) -> Result<Self> {
        settings.validate()?;
        let cnip = if settings.bypass_cn {
            load_cn_ip(work_dir, fetcher).await?
        } else {
            Vec::new()
        };

        if settings.bypass_cn && cnip.is_empty() {
            return Err(CantoError::Config(
                "network.bypass_cn is true but cn_ip.txt has no IPv4 CIDRs".to_string(),
            ));
        }

        settings.lan_cidrs = resolve_lan_cidrs(&settings.lan_cidrs)?;
        let lan_ipv6_cidrs = resolve_lan_ipv6_cidrs(&settings.lan_ipv6_cidrs)?;
        let dns_bypass_gids = resolve_dns_bypass_gids(&settings.dns_bypass_gids);

        if let Some(warning) = check_fw4_syn_flood_warning(settings.fwmark) {
            warn!("{warning}");
        }

        prepare_kernel_tproxy()?;

        info!("Initializing transparent proxy network rules");
        setup_policy_routing(settings.fwmark, settings.rule_priority)?;
        if let Err(e) = apply_nftables(&settings, &cnip, &hints, &lan_ipv6_cidrs, &dns_bypass_gids)
        {
            let _ = teardown_policy_routing(settings.fwmark);
            return Err(e);
        }

        Ok(Self {
            settings,
            cnip,
            hints,
            lan_ipv6_cidrs,
            dns_bypass_gids,
        })
    }

    /// Atomically reloads `table inet canto` if FakeIP ranges or `clash_api` port changed.
    pub fn reload_hints(&mut self, next_hints: RuntimeNetworkHints) -> Result<bool> {
        if self.hints == next_hints {
            return Ok(false);
        }
        apply_nftables(
            &self.settings,
            &self.cnip,
            &next_hints,
            &self.lan_ipv6_cidrs,
            &self.dns_bypass_gids,
        )?;
        self.hints = next_hints;
        info!("Reloaded nftables rules for updated runtime config hints");
        Ok(true)
    }

    /// Atomically reloads `table inet canto` if `cn_ip.txt` CIDRs changed.
    pub fn reload_cnip(&mut self, next_cnip: Vec<String>) -> Result<bool> {
        if !self.settings.bypass_cn || self.cnip == next_cnip {
            return Ok(false);
        }
        apply_nftables(
            &self.settings,
            &next_cnip,
            &self.hints,
            &self.lan_ipv6_cidrs,
            &self.dns_bypass_gids,
        )?;
        self.cnip = next_cnip;
        info!(
            "Reloaded nftables rules with {} updated CN CIDRs",
            self.cnip.len()
        );
        Ok(true)
    }

    /// Generates the complete nftables ruleset string for inspection or dumping.
    pub fn dump_ruleset(
        settings: &NetworkSettings,
        work_dir: &Path,
        hints: &RuntimeNetworkHints,
    ) -> Result<String> {
        let mut network = settings.clone();
        network.lan_cidrs = resolve_lan_cidrs(&network.lan_cidrs)?;
        let lan_ipv6_cidrs = resolve_lan_ipv6_cidrs(&network.lan_ipv6_cidrs)?;
        let dns_bypass_gids = resolve_dns_bypass_gids(&network.dns_bypass_gids);
        info!("LAN CIDRs: {}", network.lan_cidrs.join(", "));
        info!("LAN IPv6 CIDRs: {}", lan_ipv6_cidrs.join(", "));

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
                if network.bypass_cn {
                    warn!(
                        "bypass_cn is true but {} is missing; dump omits set cnip",
                        cn_ip_path(work_dir).display()
                    );
                }
                Vec::new()
            }
            Err(e) => return Err(e),
        };

        Ok(NftablesManager::new(&network)
            .with_cnip(&cnip)
            .with_fakeip(&hints.fakeip_ipv4)
            .with_lan_ipv6(&lan_ipv6_cidrs)
            .with_dns_bypass_gids(&dns_bypass_gids)
            .with_clash_api_port(hints.clash_api_port)
            .dump())
    }

    /// Manually triggers teardown of all network rules and policy routing.
    pub fn teardown_manual(settings: &NetworkSettings) -> Result<()> {
        info!("Flushing transparent proxy network rules and route policies");
        leftover_cleanup(settings);
        Ok(())
    }
}

fn apply_nftables(
    settings: &NetworkSettings,
    cnip: &[String],
    hints: &RuntimeNetworkHints,
    lan_ipv6_cidrs: &[String],
    dns_bypass_gids: &[u32],
) -> Result<()> {
    NftablesManager::new(settings)
        .with_cnip(cnip)
        .with_fakeip(&hints.fakeip_ipv4)
        .with_lan_ipv6(lan_ipv6_cidrs)
        .with_dns_bypass_gids(dns_bypass_gids)
        .with_clash_api_port(hints.clash_api_port)
        .apply()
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
