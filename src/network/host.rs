#[cfg(target_os = "linux")]
use tracing::{info, warn};

#[cfg(target_os = "linux")]
use crate::error::CantoError;
use crate::error::Result;

/// Parses a POSIX `/etc/group` document and returns the numeric GID for `group_name`.
pub fn parse_group_gid(content: &str, group_name: &str) -> Option<u32> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut fields = trimmed.split(':');
        let Some(name) = fields.next() else {
            continue;
        };
        let Some(_password) = fields.next() else {
            continue;
        };
        let Some(gid) = fields.next() else {
            continue;
        };
        if name == group_name {
            return gid.parse::<u32>().ok();
        }
    }
    None
}

/// Resolves GIDs that should bypass local DNS redirection (`dns_output`).
///
/// On Linux, automatically appends the `dnsmasq` group GID when present in `/etc/group`
/// so sing-box can forward local `.lan` queries to dnsmasq without creating a loop.
pub fn resolve_dns_bypass_gids(configured: &[u32]) -> Vec<u32> {
    let mut gids = Vec::new();
    for &gid in configured {
        if !gids.contains(&gid) {
            gids.push(gid);
        }
    }

    #[cfg(target_os = "linux")]
    if let Ok(content) = std::fs::read_to_string("/etc/group")
        && let Some(dnsmasq_gid) = parse_group_gid(&content, "dnsmasq")
        && !gids.contains(&dnsmasq_gid)
    {
        info!("Auto-detected dnsmasq group GID {dnsmasq_gid} for DNS loop prevention");
        gids.push(dnsmasq_gid);
    }

    gids
}

/// Returns `true` when an OpenWrt `fw4` `input` chain jumps to `syn_flood` before
/// any rule that accepts packets carrying `fwmark`.
pub fn detect_fw4_syn_flood_risk(fw4_input_chain: &str, fwmark: u32) -> bool {
    for line in fw4_input_chain.lines() {
        let trimmed = line.trim();
        if line_accepts_fwmark(trimmed, fwmark) {
            return false;
        }
        if trimmed.contains("jump syn_flood") {
            return true;
        }
    }
    false
}

fn line_accepts_fwmark(line: &str, fwmark: u32) -> bool {
    if !line.contains("accept") {
        return false;
    }
    let tokens: Vec<&str> = line.split_whitespace().collect();
    for window in tokens.windows(3) {
        if window[0] == "meta"
            && window[1] == "mark"
            && let Ok(parsed) = crate::config::parse_u32_mark(window[2])
            && parsed == fwmark
        {
            return true;
        }
    }
    false
}

use crate::network::diagnostics::DiagnosticWarning;

/// Builds the structured warning and copyable fix command for an OpenWrt `fw4`
/// `syn_flood` rule ordering conflict.
pub fn build_fw4_syn_flood_warning(fwmark: u32) -> DiagnosticWarning {
    DiagnosticWarning {
        message: format!(
            "OpenWrt fw4 chain input runs 'jump syn_flood' before accepting canto fwmark {fwmark:#010x}; \
             install /usr/share/nftables.d/chain-pre/input/90-canto.nft (see docs/openwrt-gateway.md) \
             to avoid SYN rate limiting under high concurrency"
        ),
        fix_command: Some(format!(
            "mkdir -p /usr/share/nftables.d/chain-pre/input && \
             printf 'meta mark {fwmark:#010x} accept comment \"!canto: bypass fw4 syn_flood for tproxy traffic\";\\n' \
             > /usr/share/nftables.d/chain-pre/input/90-canto.nft && fw4 reload"
        )),
    }
}

/// Inspects OpenWrt `table inet fw4` `chain input` and returns a structured warning
/// with a copyable fix command if `syn_flood` runs before accepting canto's `fwmark`.
pub fn check_fw4_syn_flood_diagnostic(fwmark: u32) -> Option<DiagnosticWarning> {
    #[cfg(target_os = "linux")]
    {
        let output = std::process::Command::new("nft")
            .args(["list", "chain", "inet", "fw4", "input"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        if detect_fw4_syn_flood_risk(&stdout, fwmark) {
            return Some(build_fw4_syn_flood_warning(fwmark));
        }
        None
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = fwmark;
        None
    }
}

/// Inspects OpenWrt `table inet fw4` `chain input` and returns an actionable warning
/// if `syn_flood` runs before accepting canto's `fwmark`.
pub fn check_fw4_syn_flood_warning(fwmark: u32) -> Option<String> {
    check_fw4_syn_flood_diagnostic(fwmark).map(|w| w.message)
}

/// Bridge interface state relevant to `br_netfilter` + `tproxy` compatibility.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeNetfilterState {
    pub name: String,
    pub nf_call_iptables: bool,
}

/// Returns `true` when a numeric sysctl flag is non-zero.
pub fn is_sysctl_enabled(raw: &str) -> bool {
    raw.trim().parse::<u32>().is_ok_and(|value| value != 0)
}

/// Returns sorted bridge interface names where `br_netfilter` may invoke L3
/// `PREROUTING` before `ip_rcv_core()` calls `skb_orphan()`, breaking `tproxy`.
pub fn detect_bridge_nf_tproxy_risk(
    global_call_iptables: bool,
    bridges: &[BridgeNetfilterState],
    lan: bool,
    docker: bool,
) -> Vec<String> {
    if !lan && !docker {
        return Vec::new();
    }

    let mut affected = Vec::new();
    for bridge in bridges {
        if !(global_call_iptables || bridge.nf_call_iptables) {
            continue;
        }
        let is_docker_bridge = bridge.name == "docker0" || bridge.name.starts_with("docker");
        if !docker && is_docker_bridge {
            continue;
        }
        if !lan && bridge.name == "br-lan" {
            continue;
        }
        if !affected.iter().any(|name| name == &bridge.name) {
            affected.push(bridge.name.clone());
        }
    }
    affected.sort();
    affected
}

/// Builds the structured warning and copyable fix command for a `br_netfilter` +
/// `tproxy` conflict.
pub fn build_bridge_nf_tproxy_warning(
    affected: &[String],
    global_enabled: bool,
) -> DiagnosticWarning {
    let bridge_list = affected.join(", ");
    let cause = if global_enabled {
        "net.bridge.bridge-nf-call-iptables is enabled (on OpenWrt, dockerd installs /etc/sysctl.d/12-br-netfilter-ip.conf)"
    } else {
        "per-bridge bridge/nf_call_iptables is enabled"
    };
    let fix_command = if global_enabled {
        "printf 'net.bridge.bridge-nf-call-iptables = 0\\nnet.bridge.bridge-nf-call-ip6tables = 0\\n' >> /etc/sysctl.conf && sysctl -p".to_string()
    } else {
        affected
            .iter()
            .map(|bridge| format!("ip link set {bridge} type bridge nf_call_iptables 0"))
            .collect::<Vec<_>>()
            .join(" && ")
    };
    DiagnosticWarning {
        message: format!(
            "br_netfilter conflict detected on bridge(s) [{bridge_list}]: {cause}. \
             This causes tproxy to run at L2 before ip_rcv_core() calls skb_orphan(), \
             dropping skb->sk and breaking bridged tproxy traffic (often causing timeouts and \
             OutNoRoutes/ListenDrops spikes). Set net.bridge.bridge-nf-call-iptables=0 (and \
             bridge-nf-call-ip6tables=0) or disable per-bridge nf_call_iptables (see docs/openwrt-gateway.md)"
        ),
        fix_command: Some(fix_command),
    }
}

/// Inspects `br_netfilter` sysctl and per-bridge `nf_call_iptables` flags on Linux,
/// returning a structured warning with a copyable fix command when bridged `tproxy`
/// traffic risks `skb_orphan()`.
pub fn check_bridge_nf_tproxy_diagnostic(lan: bool, docker: bool) -> Option<DiagnosticWarning> {
    if !lan && !docker {
        return None;
    }

    #[cfg(target_os = "linux")]
    {
        let global_raw =
            std::fs::read_to_string("/proc/sys/net/bridge/bridge-nf-call-iptables").ok()?;
        let global_enabled = is_sysctl_enabled(&global_raw);
        let bridges = list_linux_bridges();
        let affected = detect_bridge_nf_tproxy_risk(global_enabled, &bridges, lan, docker);
        if affected.is_empty() {
            return None;
        }
        Some(build_bridge_nf_tproxy_warning(&affected, global_enabled))
    }

    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Inspects `br_netfilter` sysctl and per-bridge `nf_call_iptables` flags on Linux,
/// returning an actionable warning when bridged `tproxy` traffic risks `skb_orphan()`.
pub fn check_bridge_nf_tproxy_warning(lan: bool, docker: bool) -> Option<String> {
    check_bridge_nf_tproxy_diagnostic(lan, docker).map(|w| w.message)
}

#[cfg(target_os = "linux")]
fn list_linux_bridges() -> Vec<BridgeNetfilterState> {
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return Vec::new();
    };
    let mut bridges = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let bridge_dir = path.join("bridge");
        if !bridge_dir.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let nf_call_iptables = std::fs::read_to_string(bridge_dir.join("nf_call_iptables"))
            .ok()
            .is_some_and(|raw| is_sysctl_enabled(&raw));
        bridges.push(BridgeNetfilterState {
            name,
            nf_call_iptables,
        });
    }
    bridges
}

/// Only relaxes strict `rp_filter` (`1` -> `2`); preserves permissive `0` (OpenWrt default)
/// and already-loose `2`.
pub fn should_relax_rp_filter(current: &str) -> Option<&'static str> {
    if current.trim() == "1" {
        Some("2")
    } else {
        None
    }
}

pub(crate) fn prepare_kernel_tproxy() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        set_sysctl("/proc/sys/net/ipv4/ip_forward", "1")?;
        // Local tproxy delivers marked packets via lo; only relax strict rp_filter (1 -> 2),
        // never tighten OpenWrt's permissive 0, and do not enable all/route_localnet.
        relax_rp_filter("/proc/sys/net/ipv4/conf/all/rp_filter")?;
        relax_rp_filter("/proc/sys/net/ipv4/conf/lo/rp_filter")?;
        load_tproxy_module();
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    {
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn relax_rp_filter(path: &str) -> Result<()> {
    if let Ok(current) = std::fs::read_to_string(path)
        && let Some(target) = should_relax_rp_filter(&current)
    {
        set_sysctl(path, target)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn set_sysctl(path: &str, value: &str) -> Result<()> {
    if let Ok(current) = std::fs::read_to_string(path)
        && current.trim() == value
    {
        return Ok(());
    }
    std::fs::write(path, format!("{value}\n"))
        .map_err(|e| CantoError::Network(format!("Failed to set {path}={value}: {e}")))?;
    info!("Set {path} = {value}");
    Ok(())
}

#[cfg(target_os = "linux")]
fn load_tproxy_module() {
    let status = std::process::Command::new("modprobe")
        .arg("nft_tproxy")
        .status();
    match status {
        Ok(code) if code.success() => {
            info!("Loaded nft_tproxy module");
        }
        Ok(_) => {
            warn!("modprobe nft_tproxy failed; kernel may already have tproxy built in");
        }
        Err(e) => {
            warn!("Could not invoke modprobe nft_tproxy: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_group_gid_finds_dnsmasq_and_skips_malformed_lines() {
        let content = "\
root:x:0:
# comment
malformed-line
only:two
dnsmasq:x:453:dnsmasq
nobody:x:65534:
";
        assert_eq!(parse_group_gid(content, "dnsmasq"), Some(453));
        assert_eq!(parse_group_gid(content, "missing"), None);
    }

    #[test]
    fn test_detect_fw4_syn_flood_risk() {
        let risky = r#"
table inet fw4 {
    chain input {
        type filter hook input priority filter; policy drop;
        meta mark 0x00067890 accept
        iif "lo" accept
        ct state vmap { established : accept, related : accept }
        tcp flags & (fin | syn | rst | ack) == syn jump syn_flood
        iifname "br-lan" jump input_lan
    }
}
"#;
        assert!(detect_fw4_syn_flood_risk(risky, 0x67891));

        let safe_padded = r#"
chain input {
    meta mark 0x00067891 accept comment "!canto"
    tcp flags & (fin | syn | rst | ack) == syn jump syn_flood
}
"#;
        assert!(!detect_fw4_syn_flood_risk(safe_padded, 0x67891));

        let safe_decimal = r#"
chain input {
    meta mark 424081 accept
    tcp flags & (fin | syn | rst | ack) == syn jump syn_flood
}
"#;
        assert!(!detect_fw4_syn_flood_risk(safe_decimal, 0x67891));

        let no_syn_flood = "chain input {\n    iif \"lo\" accept\n}\n";
        assert!(!detect_fw4_syn_flood_risk(no_syn_flood, 0x67891));
    }

    #[test]
    fn test_should_relax_rp_filter_never_tightens_zero() {
        assert_eq!(should_relax_rp_filter("1\n"), Some("2"));
        assert_eq!(should_relax_rp_filter("1"), Some("2"));
        assert_eq!(should_relax_rp_filter("0\n"), None);
        assert_eq!(should_relax_rp_filter("2\n"), None);
    }

    #[test]
    fn test_is_sysctl_enabled() {
        assert!(is_sysctl_enabled("1\n"));
        assert!(is_sysctl_enabled("2"));
        assert!(!is_sysctl_enabled("0\n"));
        assert!(!is_sysctl_enabled(""));
        assert!(!is_sysctl_enabled("abc"));
    }

    #[test]
    fn test_detect_bridge_nf_tproxy_risk() {
        let bridges = vec![
            BridgeNetfilterState {
                name: "docker0".to_string(),
                nf_call_iptables: false,
            },
            BridgeNetfilterState {
                name: "br-lan".to_string(),
                nf_call_iptables: false,
            },
        ];

        assert_eq!(
            detect_bridge_nf_tproxy_risk(true, &bridges, true, true),
            vec!["br-lan", "docker0"]
        );
        assert_eq!(
            detect_bridge_nf_tproxy_risk(true, &bridges, true, false),
            vec!["br-lan"]
        );
        assert!(detect_bridge_nf_tproxy_risk(true, &bridges, false, false).is_empty());

        let with_custom = vec![
            BridgeNetfilterState {
                name: "br-custom".to_string(),
                nf_call_iptables: false,
            },
            BridgeNetfilterState {
                name: "docker0".to_string(),
                nf_call_iptables: false,
            },
            BridgeNetfilterState {
                name: "br-lan".to_string(),
                nf_call_iptables: false,
            },
        ];
        assert_eq!(
            detect_bridge_nf_tproxy_risk(true, &with_custom, false, true),
            vec!["br-custom", "docker0"]
        );

        let per_bridge = vec![
            BridgeNetfilterState {
                name: "br-lan".to_string(),
                nf_call_iptables: true,
            },
            BridgeNetfilterState {
                name: "docker0".to_string(),
                nf_call_iptables: false,
            },
        ];
        assert_eq!(
            detect_bridge_nf_tproxy_risk(false, &per_bridge, true, true),
            vec!["br-lan"]
        );
        assert!(detect_bridge_nf_tproxy_risk(false, &per_bridge, false, true).is_empty());
        assert!(detect_bridge_nf_tproxy_risk(true, &[], true, true).is_empty());
    }
}
