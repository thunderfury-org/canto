#[cfg(target_os = "linux")]
use std::process::Command;
use tracing::debug;
#[cfg(target_os = "linux")]
use tracing::{info, warn};

use crate::config::{Ipv6Policy, MarkMatch, NetworkSettings, PortsFilter, RuntimeNetworkHints};
#[cfg(target_os = "linux")]
use crate::error::CantoError;
use crate::error::Result;
use crate::network::lan::{baseline_lan_ipv6_cidrs, fallback_lan_cidrs};

pub const TABLE_NAME: &str = "canto";
pub const TABLE_FAMILY: &str = "inet";
/// Default docker bridge only. Do not glob `br-*`; OpenWrt LAN is `br-lan`.
const DOCKER_IIFNAME: &str = "docker0";
const RESERVED_IPV6_CIDRS: &[&str] = &[
    "::/128",
    "::1/128",
    "::ffff:0:0/96",
    "64:ff9b::/96",
    "100::/64",
    "2001:db8::/32",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedNetworkAssets {
    pub lan_ipv4: Vec<String>,
    pub lan_ipv6: Vec<String>,
    pub cnip: Vec<String>,
    pub cnip_ipv6: Vec<String>,
    pub dns_bypass_gids: Vec<u32>,
    pub hints: RuntimeNetworkHints,
    pub web_port: Option<u16>,
}

pub struct NftablesManager<'a> {
    settings: &'a NetworkSettings,
    assets: Option<&'a ResolvedNetworkAssets>,
}

impl<'a> NftablesManager<'a> {
    pub fn new(settings: &'a NetworkSettings) -> Self {
        Self {
            settings,
            assets: None,
        }
    }

    pub fn with_assets(mut self, assets: &'a ResolvedNetworkAssets) -> Self {
        self.assets = Some(assets);
        self
    }

    pub fn dump(&self) -> String {
        self.generate_ruleset()
    }

    /// Wraps the full ruleset in a single atomic nftables transaction.
    pub fn apply_script(&self) -> String {
        format!(
            "add table {TABLE_FAMILY} {TABLE_NAME}\ndelete table {TABLE_FAMILY} {TABLE_NAME}\n{}",
            self.generate_ruleset()
        )
    }

    /// Generates the complete nftables configuration based on network settings and resolved assets.
    pub fn generate_ruleset(&self) -> String {
        let tproxy_port = self.settings.tproxy_port;
        let fwmark = self.settings.fwmark;
        let ipv6_policy = self.settings.ipv6;
        let lan_cidrs = self.lan_ipv4_cidrs().join(",\n            ");
        let lan_ipv6_cidrs = self.lan_ipv6_cidrs().join(",\n            ");
        let fakeip = self.fakeip_ipv4();
        let fakeip_v6 = self.fakeip_ipv6();
        let cnip = self.cnip_cidrs();
        let cnip_v6 = self.active_cnip_ipv6_cidrs();
        let sets = self.build_optional_sets(&lan_ipv6_cidrs, fakeip, fakeip_v6, cnip, cnip_v6);

        let proto_match = match (self.settings.tcp, self.settings.udp) {
            (true, true) => Some("meta l4proto { tcp, udp }"),
            (true, false) => Some("meta l4proto tcp"),
            (false, true) => Some("meta l4proto udp"),
            (false, false) => None,
        };
        let port_match = match self.settings.ports {
            PortsFilter::All => "",
            _ => " th dport @proxy_ports",
        };
        let fakeip_prerouting_line = match proto_match {
            Some(proto) if !fakeip.is_empty() => format!(
                "\n        ip daddr @fakeip_ipv4 {proto} tproxy ip to :{tproxy_port} meta mark set {fwmark} accept"
            ),
            _ => String::new(),
        };
        let fakeip_v6_prerouting_line = match proto_match {
            Some(proto) if !fakeip_v6.is_empty() => format!(
                "\n        ip6 daddr @fakeip_ipv6 {proto} tproxy ip6 to :{tproxy_port} meta mark set {fwmark} accept"
            ),
            _ => String::new(),
        };
        let fakeip_output_line = match proto_match {
            Some(proto) if !fakeip.is_empty() => {
                format!("\n        ip daddr @fakeip_ipv4 {proto} meta mark set {fwmark} accept")
            }
            _ => String::new(),
        };
        let fakeip_v6_output_line = match proto_match {
            Some(proto) if ipv6_policy == Ipv6Policy::Tproxy && !fakeip_v6.is_empty() => {
                format!("\n        ip6 daddr @fakeip_ipv6 {proto} meta mark set {fwmark} accept")
            }
            _ => String::new(),
        };
        let cnip_line = if cnip.is_empty() {
            String::new()
        } else {
            "\n        ip daddr @cnip return".to_string()
        };
        let cnip_v6_line = if cnip_v6.is_empty() {
            String::new()
        } else {
            "\n        ip6 daddr @cnip_ipv6 return".to_string()
        };

        let tproxy_v4_verb = if ipv6_policy == Ipv6Policy::Tproxy {
            "tproxy ip to"
        } else {
            "tproxy to"
        };
        let capture_prerouting_rule = match proto_match {
            Some(proto) => {
                format!(
                    "{proto}{port_match} {tproxy_v4_verb} :{tproxy_port} meta mark set {fwmark} accept"
                )
            }
            None => "return".to_string(),
        };
        let capture_prerouting_v6_rule = match proto_match {
            Some(proto) => {
                format!(
                    "{proto}{port_match} tproxy ip6 to :{tproxy_port} meta mark set {fwmark} accept"
                )
            }
            None => "return".to_string(),
        };
        let capture_output_rule = match proto_match {
            Some(proto) => format!("{proto}{port_match} meta mark set {fwmark}"),
            None => "return".to_string(),
        };
        let mark_out_body = self.build_tproxy_mark_out(proto_match);

        let (dns_helper_chain, dns_prerouting_body) = self.build_dns_prerouting();
        let dns_output_body = self.build_dns_output();
        let (tproxy_helper_chain, tproxy_prerouting_body) = self.build_tproxy_prerouting(
            &fakeip_prerouting_line,
            &fakeip_v6_prerouting_line,
            &cnip_line,
            &cnip_v6_line,
            &capture_prerouting_rule,
            &capture_prerouting_v6_rule,
        );
        let tproxy_output_body = self.build_tproxy_output(
            &fakeip_output_line,
            &fakeip_v6_output_line,
            &cnip_line,
            &cnip_v6_line,
            &capture_output_rule,
        );
        let ipv6_block_chains = self.build_ipv6_block_chains(fakeip_v6, cnip_v6);
        let input_protect_body = self.build_input_protect();

        format!(
            r#"table inet {TABLE_NAME} {{
    set reserved_ipv4 {{
        type ipv4_addr
        flags interval
        auto-merge
        elements = {{
            0.0.0.0/8,
            10.0.0.0/8,
            100.64.0.0/10,
            127.0.0.0/8,
            169.254.0.0/16,
            172.16.0.0/12,
            192.0.0.0/24,
            192.0.2.0/24,
            192.88.99.0/24,
            192.168.0.0/16,
            198.51.100.0/24,
            203.0.113.0/24,
            224.0.0.0/4,
            240.0.0.0/4
        }}
    }}

    set lan_ipv4 {{
        type ipv4_addr
        flags interval
        auto-merge
        elements = {{
            {lan_cidrs}
        }}
    }}

{sets}{dns_helper_chain}    chain dns_prerouting {{
        type nat hook prerouting priority -110; policy accept;
{dns_prerouting_body}
    }}

    chain dns_output {{
        type nat hook output priority -110; policy accept;
{dns_output_body}
    }}

{tproxy_helper_chain}    chain tproxy_prerouting {{
        type filter hook prerouting priority mangle - 10; policy accept;
{tproxy_prerouting_body}
    }}

    chain tproxy_output {{
        type route hook output priority mangle - 10; policy accept;
{tproxy_output_body}
    }}

    chain tproxy_mark_out {{
        type filter hook prerouting priority mangle; policy accept;
{mark_out_body}
    }}

{ipv6_block_chains}    chain input_protect {{
        type filter hook input priority filter; policy accept;
{input_protect_body}
    }}
}}
"#
        )
    }

    fn build_optional_sets(
        &self,
        lan_ipv6_cidrs: &str,
        fakeip: &[String],
        fakeip_v6: &[String],
        cnip: &[String],
        cnip_v6: &[String],
    ) -> String {
        let mut out = String::new();
        let ipv6_active = self.settings.ipv6 != Ipv6Policy::Passthrough;
        if ipv6_active {
            let reserved_v6 = RESERVED_IPV6_CIDRS.join(",\n            ");
            out.push_str(&format_interval_set(
                "reserved_ipv6",
                "ipv6_addr",
                &reserved_v6,
            ));
        }
        if self.settings.lan || self.has_web_port() || ipv6_active {
            out.push_str(&format_interval_set(
                "lan_ipv6",
                "ipv6_addr",
                lan_ipv6_cidrs,
            ));
        }
        if self.settings.docker && !self.settings.docker_cidrs.is_empty() {
            let elements = self
                .settings
                .docker_cidrs
                .iter()
                .map(|c| c.trim())
                .collect::<Vec<_>>()
                .join(",\n            ");
            out.push_str(&format_interval_set("docker_ipv4", "ipv4_addr", &elements));
        }
        if self.settings.docker && !self.settings.docker_ipv6_cidrs.is_empty() {
            let elements = self
                .settings
                .docker_ipv6_cidrs
                .iter()
                .map(|c| c.trim())
                .collect::<Vec<_>>()
                .join(",\n            ");
            out.push_str(&format_interval_set("docker_ipv6", "ipv6_addr", &elements));
        }
        if let Some(ports) = self.settings.ports.ports() {
            let elements = ports
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(
                r#"    set proxy_ports {{
        type inet_service
        elements = {{ {elements} }}
    }}

"#
            ));
        }
        if !fakeip.is_empty() {
            let elements = fakeip.join(",\n            ");
            out.push_str(&format_interval_set("fakeip_ipv4", "ipv4_addr", &elements));
        }
        if ipv6_active && !fakeip_v6.is_empty() {
            let elements = fakeip_v6.join(",\n            ");
            out.push_str(&format_interval_set("fakeip_ipv6", "ipv6_addr", &elements));
        }
        if !cnip.is_empty() {
            let elements = cnip.join(",\n            ");
            out.push_str(&format_interval_set("cnip", "ipv4_addr", &elements));
        }
        if !cnip_v6.is_empty() {
            let elements = cnip_v6.join(",\n            ");
            out.push_str(&format_interval_set("cnip_ipv6", "ipv6_addr", &elements));
        }
        out
    }

    fn build_dns_prerouting(&self) -> (String, String) {
        if !self.settings.lan && !self.settings.docker {
            return (String::new(), "        return".to_string());
        }
        let dns_port = self.settings.dns_port;
        let helper_chain = format!(
            r#"    chain dns_prerouting_redirect {{
        meta l4proto {{ tcp, udp }} th dport 53 redirect to :{dns_port}
    }}

"#
        );
        let mut lines = vec![
            format!("        meta mark {} return", self.settings.routing_mark),
            format!("        meta mark {} return", self.settings.fwmark),
        ];
        if self.settings.docker {
            for matcher in self.docker_inet_matches() {
                lines.push(format!("        {matcher} goto dns_prerouting_redirect"));
            }
        }
        if self.settings.lan {
            lines.push("        ip saddr @lan_ipv4 goto dns_prerouting_redirect".to_string());
            lines.push("        ip6 saddr @lan_ipv6 goto dns_prerouting_redirect".to_string());
        }
        lines.push("        return".to_string());
        (helper_chain, lines.join("\n"))
    }

    fn build_dns_output(&self) -> String {
        if !self.settings.local {
            return "        return".to_string();
        }
        let mut lines = vec![
            format!("        meta mark {} return", self.settings.routing_mark),
            format!("        meta mark {} return", self.settings.fwmark),
        ];
        let bypass_gids = self.dns_bypass_gids();
        if !bypass_gids.is_empty() {
            let gids = bypass_gids
                .iter()
                .map(|g| g.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("        meta skgid {{ {gids} }} return"));
        }
        lines.push(format!(
            "        meta l4proto {{ tcp, udp }} th dport 53 redirect to :{}",
            self.settings.dns_port
        ));
        lines.join("\n")
    }

    fn build_tproxy_prerouting(
        &self,
        fakeip_line: &str,
        fakeip_v6_line: &str,
        cnip_line: &str,
        cnip_v6_line: &str,
        capture_rule: &str,
        capture_v6_rule: &str,
    ) -> (String, String) {
        if !self.settings.lan && !self.settings.docker {
            return (String::new(), "        return".to_string());
        }
        let ipv6_tproxy = self.settings.ipv6 == Ipv6Policy::Tproxy;
        let has_ipv6_sources =
            ipv6_tproxy && (self.settings.lan || self.docker_ipv6_match().is_some());

        let mut helper_chain = format!(
            r#"    chain tproxy_prerouting_capture {{
        meta l4proto {{ tcp, udp }} th dport 53 return{fakeip_line}
        ip daddr @reserved_ipv4 return{cnip_line}
        {capture_rule}
    }}

"#
        );
        if has_ipv6_sources {
            helper_chain.push_str(&format!(
                r#"    chain tproxy_prerouting_capture_ipv6 {{
        meta l4proto {{ tcp, udp }} th dport 53 return{fakeip_v6_line}
        ip6 daddr @reserved_ipv6 return
        ip6 daddr @lan_ipv6 return{cnip_v6_line}
        {capture_v6_rule}
    }}

"#
            ));
        }

        let mut lines = Vec::new();
        if !ipv6_tproxy {
            lines.push("        meta nfproto ipv6 return".to_string());
        }
        lines.push(format!(
            "        meta mark {} return",
            self.settings.routing_mark
        ));
        lines.push(format!("        meta mark {} return", self.settings.fwmark));
        if self.settings.docker {
            if ipv6_tproxy {
                lines.push(format!(
                    "        {} goto tproxy_prerouting_capture",
                    self.docker_ipv4_match(true)
                ));
                if let Some(v6_match) = self.docker_ipv6_match() {
                    lines.push(format!(
                        "        {v6_match} goto tproxy_prerouting_capture_ipv6"
                    ));
                }
            } else {
                lines.push(format!(
                    "        {} goto tproxy_prerouting_capture",
                    self.docker_ipv4_match(false)
                ));
            }
        }
        if self.settings.lan {
            lines.push("        ip saddr @lan_ipv4 goto tproxy_prerouting_capture".to_string());
            if ipv6_tproxy {
                lines.push(
                    "        ip6 saddr @lan_ipv6 goto tproxy_prerouting_capture_ipv6".to_string(),
                );
            }
        }
        lines.push("        return".to_string());
        (helper_chain, lines.join("\n"))
    }

    fn build_tproxy_output(
        &self,
        fakeip_line: &str,
        fakeip_v6_line: &str,
        cnip_line: &str,
        cnip_v6_line: &str,
        capture_rule: &str,
    ) -> String {
        if !self.settings.local {
            return "        return".to_string();
        }
        let ipv6_tproxy = self.settings.ipv6 == Ipv6Policy::Tproxy;
        let mut lines = Vec::new();
        if !ipv6_tproxy {
            lines.push("        meta nfproto ipv6 return".to_string());
        }
        lines.push(format!(
            "        meta mark {} return",
            self.settings.routing_mark
        ));
        lines.push(format!("        meta mark {} return", self.settings.fwmark));
        for mark in &self.settings.bypass_marks {
            lines.push(format!("        {} return", format_mark_match(*mark)));
        }
        lines.push(format!(
            "        meta l4proto {{ tcp, udp }} th dport 53 return{fakeip_line}{fakeip_v6_line}"
        ));
        if ipv6_tproxy {
            lines.push("        ip daddr @reserved_ipv4 return".to_string());
            lines.push("        ip6 daddr @reserved_ipv6 return".to_string());
            lines.push("        ip6 daddr @lan_ipv6 return".to_string());
            if !cnip_line.is_empty() {
                lines.push("        ip daddr @cnip return".to_string());
            }
            if !cnip_v6_line.is_empty() {
                lines.push("        ip6 daddr @cnip_ipv6 return".to_string());
            }
        } else {
            lines.push(format!("        ip daddr @reserved_ipv4 return{cnip_line}"));
        }
        lines.push(format!("        {capture_rule}"));
        lines.join("\n")
    }

    fn build_tproxy_mark_out(&self, proto_match: Option<&str>) -> String {
        let fwmark = self.settings.fwmark;
        let tproxy_port = self.settings.tproxy_port;
        if self.settings.ipv6 == Ipv6Policy::Tproxy {
            match proto_match {
                Some(proto) if self.settings.local => format!(
                    "        meta nfproto ipv4 meta mark {fwmark} {proto} tproxy ip to :{tproxy_port} accept\n        meta nfproto ipv6 meta mark {fwmark} {proto} tproxy ip6 to :{tproxy_port} accept"
                ),
                _ => "        return".to_string(),
            }
        } else {
            let rule = match proto_match {
                Some(proto) if self.settings.local => {
                    format!("meta mark {fwmark} {proto} tproxy to :{tproxy_port} accept")
                }
                _ => "return".to_string(),
            };
            format!("        meta nfproto ipv6 return\n        {rule}")
        }
    }

    fn build_ipv6_block_chains(&self, fakeip_v6: &[String], cnip_v6: &[String]) -> String {
        if self.settings.ipv6 != Ipv6Policy::Block {
            return String::new();
        }
        let mut out = String::new();
        let fakeip_reject = if fakeip_v6.is_empty() {
            String::new()
        } else {
            "\n        ip6 daddr @fakeip_ipv6 meta l4proto { tcp, udp } reject".to_string()
        };
        let cnip_return = if cnip_v6.is_empty() {
            String::new()
        } else {
            "\n        ip6 daddr @cnip_ipv6 return".to_string()
        };

        let docker_v6 = self.docker_ipv6_match_in_ipv6_chain();
        let has_forward_sources = self.settings.lan || docker_v6.is_some();
        if self.settings.lan || self.settings.docker {
            if has_forward_sources {
                out.push_str(&format!(
                    r#"    chain ipv6_block_forward_filter {{{fakeip_reject}
        ip6 daddr @reserved_ipv6 return
        ip6 daddr @lan_ipv6 return{cnip_return}
        meta l4proto {{ tcp, udp }} reject
    }}

"#
                ));
            }
            let mut lines = vec![
                "        meta nfproto != ipv6 return".to_string(),
                format!("        meta mark {} return", self.settings.routing_mark),
                format!("        meta mark {} return", self.settings.fwmark),
                "        meta l4proto ipv6-icmp return".to_string(),
                "        meta l4proto { tcp, udp } th dport 53 return".to_string(),
            ];
            if let Some(matcher) = docker_v6 {
                lines.push(format!("        {matcher} goto ipv6_block_forward_filter"));
            }
            if self.settings.lan {
                lines
                    .push("        ip6 saddr @lan_ipv6 goto ipv6_block_forward_filter".to_string());
            }
            lines.push("        return".to_string());
            let body = lines.join("\n");
            out.push_str(&format!(
                r#"    chain ipv6_block_forward {{
        type filter hook forward priority filter; policy accept;
{body}
    }}

"#
            ));
        }

        if self.settings.local {
            let mut lines = vec![
                "        meta nfproto != ipv6 return".to_string(),
                format!("        meta mark {} return", self.settings.routing_mark),
                format!("        meta mark {} return", self.settings.fwmark),
            ];
            for mark in &self.settings.bypass_marks {
                lines.push(format!("        {} return", format_mark_match(*mark)));
            }
            lines.push("        meta l4proto ipv6-icmp return".to_string());
            lines.push("        meta l4proto { tcp, udp } th dport 53 return".to_string());
            if !fakeip_v6.is_empty() {
                lines.push(
                    "        ip6 daddr @fakeip_ipv6 meta l4proto { tcp, udp } reject".to_string(),
                );
            }
            lines.push("        ip6 daddr @reserved_ipv6 return".to_string());
            lines.push("        ip6 daddr @lan_ipv6 return".to_string());
            if !cnip_v6.is_empty() {
                lines.push("        ip6 daddr @cnip_ipv6 return".to_string());
            }
            lines.push("        meta l4proto { tcp, udp } reject".to_string());
            let body = lines.join("\n");
            out.push_str(&format!(
                r#"    chain ipv6_block_output {{
        type filter hook output priority filter; policy accept;
{body}
    }}

"#
            ));
        }

        out
    }

    fn build_input_protect(&self) -> String {
        let mut lines = vec!["        iif \"lo\" accept".to_string()];
        if self.settings.lan {
            lines.push("        ip saddr @lan_ipv4 accept".to_string());
            lines.push("        ip6 saddr @lan_ipv6 accept".to_string());
        } else if let Some(web_port) = self.assets.and_then(|a| a.web_port) {
            lines.push(format!(
                "        ip saddr @lan_ipv4 tcp dport {web_port} accept"
            ));
            lines.push(format!(
                "        ip6 saddr @lan_ipv6 tcp dport {web_port} accept"
            ));
        }
        if self.settings.docker {
            for matcher in self.docker_inet_matches() {
                lines.push(format!("        {matcher} accept"));
            }
        }
        let tcp_ports = self
            .protected_tcp_ports()
            .into_iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let udp_ports = self
            .protected_udp_ports()
            .into_iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("        tcp dport {{ {tcp_ports} }} reject"));
        lines.push(format!("        udp dport {{ {udp_ports} }} reject"));
        lines.join("\n")
    }

    fn has_web_port(&self) -> bool {
        self.assets.and_then(|a| a.web_port).is_some()
    }

    fn protected_udp_ports(&self) -> Vec<u16> {
        let mut ports = vec![
            self.settings.mixed_port,
            self.settings.tproxy_port,
            self.settings.dns_port,
        ];
        if let Some(api_port) = self.assets.and_then(|a| a.hints.clash_api_port) {
            ports.push(api_port);
        }
        ports.sort_unstable();
        ports.dedup();
        ports
    }

    fn protected_tcp_ports(&self) -> Vec<u16> {
        let mut ports = self.protected_udp_ports();
        if let Some(web_port) = self.assets.and_then(|a| a.web_port) {
            ports.push(web_port);
        }
        ports.sort_unstable();
        ports.dedup();
        ports
    }

    /// Returns Docker source matchers for family-agnostic chains (`dns_prerouting`, `input_protect`).
    fn docker_inet_matches(&self) -> Vec<String> {
        let has_v4 = !self.settings.docker_cidrs.is_empty();
        let has_v6 = !self.settings.docker_ipv6_cidrs.is_empty();
        match (has_v4, has_v6) {
            (false, false) => vec![format!("iifname \"{DOCKER_IIFNAME}\"")],
            (true, false) => vec!["ip saddr @docker_ipv4".to_string()],
            (false, true) => vec![
                format!("meta nfproto ipv4 iifname \"{DOCKER_IIFNAME}\""),
                "ip6 saddr @docker_ipv6".to_string(),
            ],
            (true, true) => vec![
                "ip saddr @docker_ipv4".to_string(),
                "ip6 saddr @docker_ipv6".to_string(),
            ],
        }
    }

    fn docker_ipv4_match(&self, explicit_nfproto: bool) -> String {
        if !self.settings.docker_cidrs.is_empty() {
            "ip saddr @docker_ipv4".to_string()
        } else if explicit_nfproto {
            format!("meta nfproto ipv4 iifname \"{DOCKER_IIFNAME}\"")
        } else {
            format!("iifname \"{DOCKER_IIFNAME}\"")
        }
    }

    fn docker_ipv6_match(&self) -> Option<String> {
        if !self.settings.docker {
            return None;
        }
        if !self.settings.docker_ipv6_cidrs.is_empty() {
            Some("ip6 saddr @docker_ipv6".to_string())
        } else if self.settings.docker_cidrs.is_empty() {
            Some(format!("meta nfproto ipv6 iifname \"{DOCKER_IIFNAME}\""))
        } else {
            None
        }
    }

    fn docker_ipv6_match_in_ipv6_chain(&self) -> Option<String> {
        if !self.settings.docker {
            return None;
        }
        if !self.settings.docker_ipv6_cidrs.is_empty() {
            Some("ip6 saddr @docker_ipv6".to_string())
        } else if self.settings.docker_cidrs.is_empty() {
            Some(format!("iifname \"{DOCKER_IIFNAME}\""))
        } else {
            None
        }
    }

    fn lan_ipv4_cidrs(&self) -> Vec<String> {
        if let Some(assets) = self.assets
            && !assets.lan_ipv4.is_empty()
        {
            assets.lan_ipv4.clone()
        } else if !self.settings.lan_cidrs.is_empty() {
            self.settings.lan_cidrs.clone()
        } else {
            fallback_lan_cidrs()
        }
    }

    fn lan_ipv6_cidrs(&self) -> Vec<String> {
        if let Some(assets) = self.assets
            && !assets.lan_ipv6.is_empty()
        {
            assets.lan_ipv6.clone()
        } else if !self.settings.lan_ipv6_cidrs.is_empty() {
            let mut out = baseline_lan_ipv6_cidrs();
            for cidr in &self.settings.lan_ipv6_cidrs {
                let trimmed = cidr.trim();
                if !out.iter().any(|existing| existing == trimmed) {
                    out.push(trimmed.to_string());
                }
            }
            out
        } else {
            baseline_lan_ipv6_cidrs()
        }
    }

    fn fakeip_ipv4(&self) -> &[String] {
        self.assets
            .map(|a| a.hints.fakeip_ipv4.as_slice())
            .unwrap_or(&[])
    }

    fn fakeip_ipv6(&self) -> &[String] {
        self.assets
            .map(|a| a.hints.fakeip_ipv6.as_slice())
            .unwrap_or(&[])
    }

    fn cnip_cidrs(&self) -> &[String] {
        self.assets.map(|a| a.cnip.as_slice()).unwrap_or(&[])
    }

    fn active_cnip_ipv6_cidrs(&self) -> &[String] {
        if self.settings.ipv6 == Ipv6Policy::Passthrough || !self.settings.bypass_cn {
            return &[];
        }
        self.assets.map(|a| a.cnip_ipv6.as_slice()).unwrap_or(&[])
    }

    fn dns_bypass_gids(&self) -> &[u32] {
        self.assets
            .map(|a| a.dns_bypass_gids.as_slice())
            .unwrap_or(&[])
    }

    /// Atomically replaces `table inet canto` via a single `nft -f -` transaction.
    pub fn apply(&self) -> Result<()> {
        let script = self.apply_script();

        #[cfg(target_os = "linux")]
        {
            info!("Applying nftables ruleset atomically for table '{TABLE_FAMILY} {TABLE_NAME}'");

            let mut child = Command::new("nft")
                .arg("-f")
                .arg("-")
                .stdin(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| CantoError::Network(format!("Failed to execute nft command: {e}")))?;

            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                stdin.write_all(script.as_bytes())?;
            }

            let output = child.wait_with_output()?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(CantoError::CommandFailed {
                    command: "nft -f -".to_string(),
                    code: output.status.code().unwrap_or(-1),
                    stderr: stderr.to_string(),
                });
            }

            info!("nftables ruleset applied successfully");
            Ok(())
        }

        #[cfg(not(target_os = "linux"))]
        {
            debug!("Non-Linux system detected. Generated nftables script:\n{script}");
            debug!("Skipping nftables application on non-Linux OS");
            Ok(())
        }
    }

    /// Read-only existence check for `table inet canto`.
    /// Returns `Ok(false)` when the table was externally deleted, and `Err` on command failure.
    pub fn table_exists() -> Result<bool> {
        #[cfg(target_os = "linux")]
        {
            let output = Command::new("nft")
                .args(["list", "table", TABLE_FAMILY, TABLE_NAME])
                .output()
                .map_err(|e| CantoError::Network(format!("Failed to execute nft command: {e}")))?;
            if output.status.success() {
                return Ok(true);
            }
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("No such file or directory") || stderr.contains("does not exist") {
                return Ok(false);
            }
            Err(CantoError::CommandFailed {
                command: format!("nft list table {TABLE_FAMILY} {TABLE_NAME}"),
                code: output.status.code().unwrap_or(-1),
                stderr: stderr.to_string(),
            })
        }

        #[cfg(not(target_os = "linux"))]
        {
            Ok(true)
        }
    }

    /// Flushes and removes the canto table from nftables.
    pub fn flush(&self) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            debug!("Deleting nftables table '{TABLE_FAMILY} {TABLE_NAME}'");
            let output = Command::new("nft")
                .args(["delete", "table", TABLE_FAMILY, TABLE_NAME])
                .output();

            match output {
                Ok(out) if out.status.success() => {
                    info!("Removed nftables table '{TABLE_FAMILY} {TABLE_NAME}'");
                }
                Ok(_) => {
                    debug!("Table '{TABLE_FAMILY} {TABLE_NAME}' did not exist or already removed");
                }
                Err(e) => {
                    warn!("Failed to invoke nft delete: {e}");
                }
            }
            Ok(())
        }

        #[cfg(not(target_os = "linux"))]
        {
            debug!("Skipping nftables cleanup on non-Linux OS");
            Ok(())
        }
    }
}

fn format_mark_match(mark: MarkMatch) -> String {
    match mark.mask {
        Some(mask) => format!("meta mark & {mask:#x} == {:#x}", mark.value),
        None => format!("meta mark {:#x}", mark.value),
    }
}

fn format_interval_set(name: &str, addr_type: &str, elements: &str) -> String {
    format!(
        r#"    set {name} {{
        type {addr_type}
        flags interval
        auto-merge
        elements = {{
            {elements}
        }}
    }}

"#
    )
}

#[cfg(test)]
#[path = "nftables_tests.rs"]
mod tests;
