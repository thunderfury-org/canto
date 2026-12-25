use std::net::Ipv6Addr;
use tracing::{info, warn};

use crate::error::{CantoError, Result};

const FALLBACK_LAN_CIDRS: &[&str] = &["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"];
const BASELINE_LAN_IPV6_CIDRS: &[&str] = &["fe80::/10", "fc00::/7"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanLink {
    pub cidr: String,
    pub iface: String,
    pub src: Option<String>,
}

pub fn fallback_lan_cidrs() -> Vec<String> {
    FALLBACK_LAN_CIDRS
        .iter()
        .map(|cidr| (*cidr).to_string())
        .collect()
}

pub fn baseline_lan_ipv6_cidrs() -> Vec<String> {
    BASELINE_LAN_IPV6_CIDRS
        .iter()
        .map(|cidr| (*cidr).to_string())
        .collect()
}

/// Resolves LAN CIDRs used as the nftables source allowlist.
///
/// Non-empty `configured` values win. Otherwise Linux auto-detects
/// `scope link` routes; other platforms and detection failures fall back to RFC1918.
pub fn resolve_lan_cidrs(configured: &[String]) -> Result<Vec<String>> {
    if !configured.is_empty() {
        let cidrs = validate_ipv4_cidrs(configured, "network.lan_cidrs")?;
        info!("Using configured LAN CIDRs: {}", cidrs.join(", "));
        return Ok(cidrs);
    }

    match detect_lan_links(true) {
        Ok(links) if !links.is_empty() => {
            let cidrs = unique_cidrs(&links);
            info!("Detected LAN CIDRs: {}", cidrs.join(", "));
            Ok(cidrs)
        }
        Ok(_) => {
            warn!("No LAN CIDRs detected; falling back to RFC1918");
            Ok(fallback_lan_cidrs())
        }
        Err(e) => {
            warn!("LAN CIDR detection failed ({e}); falling back to RFC1918");
            Ok(fallback_lan_cidrs())
        }
    }
}

/// Resolves LAN IPv6 CIDRs used for DNS anti-leak redirection and input protection.
///
/// Non-empty `configured` values win. Otherwise combines baseline `fe80::/10` and `fc00::/7`
/// with any global unicast LAN prefixes detected from `ip -6 route show`.
pub fn resolve_lan_ipv6_cidrs(configured: &[String]) -> Result<Vec<String>> {
    if !configured.is_empty() {
        let cidrs = validate_ipv6_cidrs(configured, "network.lan_ipv6_cidrs")?;
        info!("Using configured LAN IPv6 CIDRs: {}", cidrs.join(", "));
        return Ok(cidrs);
    }

    let mut cidrs = baseline_lan_ipv6_cidrs();
    if let Ok(detected) = detect_lan_ipv6_cidrs() {
        for cidr in detected {
            if !cidrs.iter().any(|existing| existing == &cidr) {
                cidrs.push(cidr);
            }
        }
    }
    info!("Resolved LAN IPv6 CIDRs: {}", cidrs.join(", "));
    Ok(cidrs)
}

pub fn validate_ipv4_cidrs(cidrs: &[String], field_name: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for cidr in cidrs {
        let trimmed = cidr.trim();
        if !is_ipv4_cidr(trimmed) {
            return Err(CantoError::Config(format!(
                "invalid IPv4 CIDR in {field_name}: {trimmed}"
            )));
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    if out.is_empty() {
        return Err(CantoError::Config(format!(
            "{field_name} is empty after validation"
        )));
    }
    Ok(out)
}

fn validate_ipv6_cidrs(cidrs: &[String], field_name: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for cidr in cidrs {
        let trimmed = cidr.trim();
        if !is_ipv6_cidr(trimmed) {
            return Err(CantoError::Config(format!(
                "invalid IPv6 CIDR in {field_name}: {trimmed}"
            )));
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    if out.is_empty() {
        return Err(CantoError::Config(format!(
            "{field_name} is empty after validation"
        )));
    }
    Ok(out)
}

pub(crate) fn is_ipv6_cidr(value: &str) -> bool {
    let Some((ip, prefix)) = value.split_once('/') else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    prefix <= 128 && ip.parse::<Ipv6Addr>().is_ok()
}

fn detect_lan_ipv6_cidrs() -> Result<Vec<String>> {
    #[cfg(target_os = "linux")]
    {
        let output = std::process::Command::new("ip")
            .args(["-6", "route", "show"])
            .output()
            .map_err(|e| CantoError::Network(format!("Failed to execute 'ip -6 route': {e}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CantoError::CommandFailed {
                command: "ip -6 route show".to_string(),
                code: output.status.code().unwrap_or(-1),
                stderr: stderr.to_string(),
            });
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(parse_ipv6_lan_cidrs(&stdout))
    }

    #[cfg(not(target_os = "linux"))]
    {
        Err(CantoError::Network(
            "LAN IPv6 CIDR auto-detect is only available on Linux".to_string(),
        ))
    }
}

/// Extracts global unicast IPv6 prefixes belonging to LAN interfaces, skipping
/// prefixes already covered by baseline `fe80::/10`, `fc00::/7`, loopback, or multicast.
pub fn parse_ipv6_lan_cidrs(route_table: &str) -> Vec<String> {
    let mut cidrs = Vec::new();
    for line in route_table.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let first = parts[0];
        if matches!(
            first,
            "default"
                | "unreachable"
                | "prohibit"
                | "blackhole"
                | "local"
                | "multicast"
                | "anycast"
        ) {
            continue;
        }
        if !is_ipv6_cidr(first) {
            continue;
        }
        let Some(iface) = parts
            .windows(2)
            .find(|pair| pair[0] == "dev")
            .map(|pair| pair[1])
        else {
            continue;
        };
        if is_skipped_iface(iface, true) || is_covered_by_baseline_ipv6(first) {
            continue;
        }
        if !cidrs.iter().any(|existing: &String| existing == first) {
            cidrs.push(first.to_string());
        }
    }
    cidrs
}

fn is_covered_by_baseline_ipv6(cidr: &str) -> bool {
    let Some((ip_str, prefix_str)) = cidr.split_once('/') else {
        return true;
    };
    let (Ok(addr), Ok(prefix)) = (ip_str.parse::<Ipv6Addr>(), prefix_str.parse::<u8>()) else {
        return true;
    };
    if prefix == 0 || addr.is_unspecified() || addr.is_loopback() {
        return true;
    }
    let seg0 = addr.segments()[0];
    let is_link_local = (seg0 & 0xffc0) == 0xfe80;
    let is_ula = (seg0 & 0xfe00) == 0xfc00;
    let is_multicast = (seg0 & 0xff00) == 0xff00;
    is_link_local || is_ula || is_multicast
}

pub(crate) fn is_ipv4_cidr(value: &str) -> bool {
    let Some((ip, prefix)) = value.split_once('/') else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    if prefix > 32 {
        return false;
    }
    let octets: Vec<&str> = ip.split('.').collect();
    if octets.len() != 4 {
        return false;
    }
    octets.iter().all(|octet| {
        octet
            .parse::<u8>()
            .is_ok_and(|n| *octet == "0" || !octet.starts_with('0') || n == 0 && octet.len() == 1)
    })
}

fn detect_lan_links(skip_veth: bool) -> Result<Vec<LanLink>> {
    #[cfg(target_os = "linux")]
    {
        let output = std::process::Command::new("ip")
            .args(["-4", "route", "show", "scope", "link"])
            .output()
            .map_err(|e| CantoError::Network(format!("Failed to execute 'ip route': {e}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CantoError::CommandFailed {
                command: "ip -4 route show scope link".to_string(),
                code: output.status.code().unwrap_or(-1),
                stderr: stderr.to_string(),
            });
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(parse_scope_link_links(&stdout, skip_veth))
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = skip_veth;
        Err(CantoError::Network(
            "LAN CIDR auto-detect is only available on Linux".to_string(),
        ))
    }
}

pub fn parse_scope_link_cidrs(route_table: &str) -> Vec<String> {
    unique_cidrs(&parse_scope_link_links(route_table, true))
}

pub fn parse_scope_link_links(route_table: &str, skip_veth: bool) -> Vec<LanLink> {
    let mut links = Vec::new();
    for line in route_table.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let cidr = parts[0];
        if !is_ipv4_cidr(cidr) || is_ignored_cidr(cidr) {
            continue;
        }
        let iface = parts
            .windows(2)
            .find(|pair| pair[0] == "dev")
            .map(|pair| pair[1]);
        let Some(iface) = iface else {
            continue;
        };
        if is_skipped_iface(iface, skip_veth) {
            continue;
        }
        let src = parts
            .windows(2)
            .find(|pair| pair[0] == "src")
            .map(|pair| pair[1].to_string());
        if !links
            .iter()
            .any(|existing: &LanLink| existing.iface == iface && existing.cidr == cidr)
        {
            links.push(LanLink {
                cidr: cidr.to_string(),
                iface: iface.to_string(),
                src,
            });
        }
    }
    links
}

fn unique_cidrs(links: &[LanLink]) -> Vec<String> {
    let mut cidrs = Vec::new();
    for link in links {
        if !cidrs.iter().any(|existing| existing == &link.cidr) {
            cidrs.push(link.cidr.clone());
        }
    }
    cidrs
}
fn is_ignored_cidr(cidr: &str) -> bool {
    cidr.starts_with("127.") || cidr.starts_with("169.254.") || cidr.starts_with("224.")
}

fn is_skipped_iface(iface: &str, skip_veth: bool) -> bool {
    let name = iface.to_ascii_lowercase();
    if name == "lo" || name == "wan" || name.ends_with("-wan") || name.contains("pppoe") {
        return true;
    }
    if name.starts_with("wan") {
        return name.chars().nth(3).is_none_or(|c| !c.is_ascii_alphabetic());
    }

    let mut prefixes: Vec<&str> = vec![
        "docker",
        "virbr",
        "vnet",
        "podman",
        "vboxnet",
        "lxcbr",
        "xenbr",
        "vmbr",
        "vmnic",
        "ovs",
        "utun",
        "tun",
        "ppp",
        "tailscale",
        "wgs",
    ];
    if skip_veth {
        prefixes.push("veth");
    }
    if prefixes
        .iter()
        .any(|prefix| name == *prefix || name.starts_with(prefix))
    {
        return true;
    }

    name == "wg"
        || name.starts_with("wg-")
        || (name.starts_with("wg") && name.chars().nth(2).is_some_and(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
192.168.1.0/24 dev br-lan proto kernel scope link src 192.168.1.1
10.10.0.0/24 dev eth0 proto kernel scope link src 10.10.0.1
172.17.0.0/16 dev docker0 proto kernel scope link src 172.17.0.1
169.254.0.0/16 dev eth0 proto kernel scope link src 169.254.12.34
192.168.8.0/24 dev wan proto kernel scope link src 192.168.8.1
100.64.0.0/10 dev tailscale0 proto kernel scope link src 100.64.0.2
192.168.50.0/24 dev wlan0 proto kernel scope link src 192.168.50.1
192.168.100.0/24 dev veth-lan-gw proto kernel scope link src 192.168.100.1
";

    #[test]
    fn test_parse_scope_link_keeps_lan_and_skips_virtual() {
        let cidrs = parse_scope_link_cidrs(TABLE);
        assert_eq!(
            cidrs,
            vec![
                "192.168.1.0/24".to_string(),
                "10.10.0.0/24".to_string(),
                "192.168.50.0/24".to_string(),
            ]
        );
    }

    #[test]
    fn test_configured_cidrs_keep_veth_and_src() {
        let links = parse_scope_link_links(TABLE, false);
        let veth = links
            .iter()
            .find(|link| link.iface == "veth-lan-gw")
            .unwrap();
        assert_eq!(veth.cidr, "192.168.100.0/24");
        assert_eq!(veth.src.as_deref(), Some("192.168.100.1"));
        assert!(links.iter().all(|link| link.iface != "docker0"));
    }

    #[test]
    fn test_resolve_configured_cidrs_and_reject_invalid() {
        let cidrs =
            resolve_lan_cidrs(&[" 192.168.5.0/24 ".to_string(), "10.0.0.0/8".to_string()]).unwrap();
        assert_eq!(cidrs, vec!["192.168.5.0/24", "10.0.0.0/8"]);

        let err = resolve_lan_cidrs(&["192.168.5.0".to_string()])
            .unwrap_err()
            .to_string();
        assert!(err.contains("invalid IPv4 CIDR"));
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn test_empty_config_falls_back_off_linux() {
        let cidrs = resolve_lan_cidrs(&[]).unwrap();
        assert_eq!(cidrs, fallback_lan_cidrs());
    }

    #[test]
    fn test_resolve_empty_config_yields_usable_cidrs() {
        let cidrs = resolve_lan_cidrs(&[]).unwrap();
        assert!(!cidrs.is_empty());
        assert!(cidrs.iter().all(|cidr| is_ipv4_cidr(cidr)));
    }

    #[test]
    fn test_parse_ipv6_lan_cidrs_keeps_gua_and_skips_baseline_and_wan() {
        let table = "\
default from 2408:8266:e00:9259::/64 via fe80::ce1a:faff:feee:daa0 dev pppoe-wan proto static metric 512 pref medium
default from 2408:8266:e3a:13a0::/60 via fe80::ce1a:faff:feee:daa0 dev pppoe-wan proto static metric 512 pref medium
unreachable 2408:8266:e3a:13a0::/60 dev lo proto static metric 2147483647 pref medium
2408:8266:e3a:13a0::/64 dev br-lan proto static metric 1024 pref medium
fd7a:115c:a1e0::9c3b:e057 dev tailscale0 proto kernel metric 256 pref medium
fdf5:9998:acfb::/64 dev br-lan proto static metric 1024 pref medium
fe80::/64 dev br-lan proto kernel metric 256 pref medium
fe80::/64 dev docker0 proto kernel metric 256 pref medium
";
        assert_eq!(
            parse_ipv6_lan_cidrs(table),
            vec!["2408:8266:e3a:13a0::/64".to_string()]
        );

        let configured =
            resolve_lan_ipv6_cidrs(&["fe80::/10".to_string(), "2408::/32".to_string()]).unwrap();
        assert_eq!(configured, vec!["fe80::/10", "2408::/32"]);
        assert!(resolve_lan_ipv6_cidrs(&["192.168.5.0/24".to_string()]).is_err());
    }
}
