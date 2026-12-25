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

/// Inspects OpenWrt `table inet fw4` `chain input` and returns an actionable warning
/// if `syn_flood` runs before accepting canto's `fwmark`.
pub fn check_fw4_syn_flood_warning(fwmark: u32) -> Option<String> {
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
            return Some(format!(
                "OpenWrt fw4 chain input runs 'jump syn_flood' before accepting canto fwmark {fwmark:#010x}; \
                 install /usr/share/nftables.d/chain-pre/input/90-canto.nft (see docs/openwrt-gateway.md) \
                 to avoid SYN rate limiting under high concurrency"
            ));
        }
        None
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = fwmark;
        None
    }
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
}
