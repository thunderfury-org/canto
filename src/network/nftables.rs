#[cfg(target_os = "linux")]
use std::process::Command;
use tracing::debug;
#[cfg(target_os = "linux")]
use tracing::{info, warn};

use crate::config::{NetworkSettings, PortsFilter, parse_mark_match};
#[cfg(target_os = "linux")]
use crate::error::CantoError;
use crate::error::Result;
use crate::network::lan::{baseline_lan_ipv6_cidrs, fallback_lan_cidrs};

pub const TABLE_NAME: &str = "canto";
pub const TABLE_FAMILY: &str = "inet";
/// Default docker bridge only. Do not glob `br-*`; OpenWrt LAN is `br-lan`.
const DOCKER_IIFNAME: &str = "docker0";

pub struct NftablesManager<'a> {
    settings: &'a NetworkSettings,
    cnip: &'a [String],
    fakeip: &'a [String],
    lan_ipv6: &'a [String],
    dns_bypass_gids: &'a [u32],
    clash_api_port: Option<u16>,
}

impl<'a> NftablesManager<'a> {
    pub fn new(settings: &'a NetworkSettings) -> Self {
        Self {
            settings,
            cnip: &[],
            fakeip: &[],
            lan_ipv6: &[],
            dns_bypass_gids: &[],
            clash_api_port: None,
        }
    }

    pub fn with_cnip(mut self, cnip: &'a [String]) -> Self {
        self.cnip = cnip;
        self
    }

    pub fn with_fakeip(mut self, fakeip: &'a [String]) -> Self {
        self.fakeip = fakeip;
        self
    }

    pub fn with_lan_ipv6(mut self, lan_ipv6: &'a [String]) -> Self {
        self.lan_ipv6 = lan_ipv6;
        self
    }

    pub fn with_dns_bypass_gids(mut self, dns_bypass_gids: &'a [u32]) -> Self {
        self.dns_bypass_gids = dns_bypass_gids;
        self
    }

    pub fn with_clash_api_port(mut self, clash_api_port: Option<u16>) -> Self {
        self.clash_api_port = clash_api_port;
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

    /// Generates the complete nftables configuration based on network settings.
    pub fn generate_ruleset(&self) -> String {
        let tproxy_port = self.settings.tproxy_port;
        let dns_port = self.settings.dns_port;
        let fwmark = self.settings.fwmark;
        let routing_mark = self.settings.routing_mark;
        let lan_cidrs = self.lan_cidrs().join(",\n            ");
        let lan_ipv6_cidrs = self.lan_ipv6_cidrs().join(",\n            ");
        let docker_match = self.docker_source_match();
        let sets = self.build_optional_sets(&lan_ipv6_cidrs);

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
            Some(proto) if !self.fakeip.is_empty() => format!(
                "\n        ip daddr @fakeip_ipv4 {proto} tproxy ip to :{tproxy_port} meta mark set {fwmark} accept"
            ),
            _ => String::new(),
        };
        let fakeip_output_line = match proto_match {
            Some(proto) if !self.fakeip.is_empty() => {
                format!("\n        ip daddr @fakeip_ipv4 {proto} meta mark set {fwmark} accept")
            }
            _ => String::new(),
        };
        let cnip_line = if self.cnip.is_empty() {
            String::new()
        } else {
            "\n        ip daddr @cnip return".to_string()
        };

        let capture_prerouting_rule = match proto_match {
            Some(proto) => {
                format!(
                    "{proto}{port_match} tproxy to :{tproxy_port} meta mark set {fwmark} accept"
                )
            }
            None => "return".to_string(),
        };
        let capture_output_rule = match proto_match {
            Some(proto) => format!("{proto}{port_match} meta mark set {fwmark}"),
            None => "return".to_string(),
        };
        let mark_out_rule = match proto_match {
            Some(proto) if self.settings.local => {
                format!("meta mark {fwmark} {proto} tproxy to :{tproxy_port} accept")
            }
            _ => "return".to_string(),
        };

        let (dns_prerouting_extra, dns_prerouting_body) =
            self.build_dns_prerouting(dns_port, fwmark, routing_mark, &docker_match);
        let dns_output_body = self.build_dns_output(dns_port, fwmark, routing_mark);
        let (tproxy_prerouting_extra, tproxy_prerouting_body) = self.build_tproxy_prerouting(
            fwmark,
            routing_mark,
            &docker_match,
            &fakeip_prerouting_line,
            &cnip_line,
            &capture_prerouting_rule,
        );
        let tproxy_output_body = self.build_tproxy_output(
            fwmark,
            routing_mark,
            &fakeip_output_line,
            &cnip_line,
            &capture_output_rule,
        );
        let input_protect_body = self.build_input_protect(&docker_match);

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

{sets}{dns_prerouting_extra}    chain dns_prerouting {{
        type nat hook prerouting priority -110; policy accept;
{dns_prerouting_body}
    }}

    chain dns_output {{
        type nat hook output priority -110; policy accept;
{dns_output_body}
    }}

{tproxy_prerouting_extra}    chain tproxy_prerouting {{
        type filter hook prerouting priority mangle - 10; policy accept;
{tproxy_prerouting_body}
    }}

    chain tproxy_output {{
        type route hook output priority mangle - 10; policy accept;
{tproxy_output_body}
    }}

    chain tproxy_mark_out {{
        type filter hook prerouting priority mangle; policy accept;
        meta nfproto ipv6 return
        {mark_out_rule}
    }}

    chain input_protect {{
        type filter hook input priority filter; policy accept;
{input_protect_body}
    }}
}}
"#
        )
    }

    fn build_optional_sets(&self, lan_ipv6_cidrs: &str) -> String {
        let mut out = String::new();
        if self.settings.lan {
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
        if !self.fakeip.is_empty() {
            let elements = self.fakeip.join(",\n            ");
            out.push_str(&format_interval_set("fakeip_ipv4", "ipv4_addr", &elements));
        }
        if !self.cnip.is_empty() {
            let elements = self.cnip.join(",\n            ");
            out.push_str(&format_interval_set("cnip", "ipv4_addr", &elements));
        }
        out
    }

    fn build_dns_prerouting(
        &self,
        dns_port: u16,
        fwmark: u32,
        routing_mark: u32,
        docker_match: &str,
    ) -> (String, String) {
        if !self.settings.lan && !self.settings.docker {
            return (String::new(), "        return".to_string());
        }
        let extra = format!(
            r#"    chain dns_prerouting_redirect {{
        meta l4proto {{ tcp, udp }} th dport 53 redirect to :{dns_port}
    }}

"#
        );
        let mut lines = vec![
            format!("        meta mark {routing_mark} return"),
            format!("        meta mark {fwmark} return"),
        ];
        if self.settings.docker {
            lines.push(format!(
                "        {docker_match} goto dns_prerouting_redirect"
            ));
        }
        if self.settings.lan {
            lines.push("        ip saddr @lan_ipv4 goto dns_prerouting_redirect".to_string());
            lines.push("        ip6 saddr @lan_ipv6 goto dns_prerouting_redirect".to_string());
        }
        lines.push("        return".to_string());
        (extra, lines.join("\n"))
    }

    fn build_dns_output(&self, dns_port: u16, fwmark: u32, routing_mark: u32) -> String {
        if !self.settings.local {
            return "        return".to_string();
        }
        let mut lines = vec![
            format!("        meta mark {routing_mark} return"),
            format!("        meta mark {fwmark} return"),
        ];
        if !self.dns_bypass_gids.is_empty() {
            let gids = self
                .dns_bypass_gids
                .iter()
                .map(|g| g.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("        meta skgid {{ {gids} }} return"));
        }
        lines.push(format!(
            "        meta l4proto {{ tcp, udp }} th dport 53 redirect to :{dns_port}"
        ));
        lines.join("\n")
    }

    fn build_tproxy_prerouting(
        &self,
        fwmark: u32,
        routing_mark: u32,
        docker_match: &str,
        fakeip_line: &str,
        cnip_line: &str,
        capture_rule: &str,
    ) -> (String, String) {
        if !self.settings.lan && !self.settings.docker {
            return (String::new(), "        return".to_string());
        }
        let extra = format!(
            r#"    chain tproxy_prerouting_capture {{
        meta l4proto {{ tcp, udp }} th dport 53 return{fakeip_line}
        ip daddr @reserved_ipv4 return{cnip_line}
        {capture_rule}
    }}

"#
        );
        let mut lines = vec![
            "        meta nfproto ipv6 return".to_string(),
            format!("        meta mark {routing_mark} return"),
            format!("        meta mark {fwmark} return"),
        ];
        if self.settings.docker {
            lines.push(format!(
                "        {docker_match} goto tproxy_prerouting_capture"
            ));
        }
        if self.settings.lan {
            lines.push("        ip saddr @lan_ipv4 goto tproxy_prerouting_capture".to_string());
        }
        lines.push("        return".to_string());
        (extra, lines.join("\n"))
    }

    fn build_tproxy_output(
        &self,
        fwmark: u32,
        routing_mark: u32,
        fakeip_line: &str,
        cnip_line: &str,
        capture_rule: &str,
    ) -> String {
        if !self.settings.local {
            return "        return".to_string();
        }
        let mut lines = vec![
            "        meta nfproto ipv6 return".to_string(),
            format!("        meta mark {routing_mark} return"),
            format!("        meta mark {fwmark} return"),
        ];
        for raw in &self.settings.bypass_marks {
            if let Ok(parsed) = parse_mark_match(raw) {
                lines.push(format!("        {} return", parsed.to_nft_expr()));
            }
        }
        lines.push(format!(
            "        meta l4proto {{ tcp, udp }} th dport 53 return{fakeip_line}"
        ));
        lines.push(format!("        ip daddr @reserved_ipv4 return{cnip_line}"));
        lines.push(format!("        {capture_rule}"));
        lines.join("\n")
    }

    fn build_input_protect(&self, docker_match: &str) -> String {
        let mut lines = vec!["        iif \"lo\" accept".to_string()];
        if self.settings.lan {
            lines.push("        ip saddr @lan_ipv4 accept".to_string());
            lines.push("        ip6 saddr @lan_ipv6 accept".to_string());
        }
        if self.settings.docker {
            lines.push(format!("        {docker_match} accept"));
        }
        let ports = self
            .protected_ports()
            .into_iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("        tcp dport {{ {ports} }} reject"));
        lines.push(format!("        udp dport {{ {ports} }} reject"));
        lines.join("\n")
    }

    fn protected_ports(&self) -> Vec<u16> {
        let mut ports = vec![
            self.settings.mixed_port,
            self.settings.tproxy_port,
            self.settings.dns_port,
        ];
        if let Some(api_port) = self.clash_api_port {
            ports.push(api_port);
        }
        ports.sort_unstable();
        ports.dedup();
        ports
    }

    fn docker_source_match(&self) -> String {
        if self.settings.docker_cidrs.is_empty() {
            format!("iifname \"{DOCKER_IIFNAME}\"")
        } else {
            "ip saddr @docker_ipv4".to_string()
        }
    }

    fn lan_cidrs(&self) -> Vec<String> {
        if self.settings.lan_cidrs.is_empty() {
            fallback_lan_cidrs()
        } else {
            self.settings.lan_cidrs.clone()
        }
    }

    fn lan_ipv6_cidrs(&self) -> Vec<String> {
        if !self.lan_ipv6.is_empty() {
            self.lan_ipv6.to_vec()
        } else if !self.settings.lan_ipv6_cidrs.is_empty() {
            self.settings.lan_ipv6_cidrs.clone()
        } else {
            baseline_lan_ipv6_cidrs()
        }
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
