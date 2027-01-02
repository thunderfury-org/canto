use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

use crate::config::{
    GatewayConfig, Ipv6Policy, PortsFilter, WebSettings, extract_runtime_network_hints,
    has_sniff_rule,
};
use crate::network::guard::protected_web_port;
use crate::network::host::{
    check_bridge_nf_tproxy_diagnostic, check_fw4_syn_flood_diagnostic,
    check_ipv6_forwarding_diagnostic, resolve_dns_bypass_gids,
};
use crate::network::lan::{resolve_lan_cidrs, resolve_lan_ipv6_cidrs};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticWarning {
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureIntentSummary {
    pub enabled: bool,
    #[serde(default)]
    pub ipv6: Ipv6Policy,
    pub lan: bool,
    pub local: bool,
    pub docker: bool,
    pub tcp: bool,
    pub udp: bool,
    pub ports: PortsFilter,
    pub bypass_cn: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayDiagnosticsSnapshot {
    pub nft_available: bool,
    pub ip_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fw4_syn_flood_warning: Option<DiagnosticWarning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub br_netfilter_warning: Option<DiagnosticWarning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6_forwarding_warning: Option<DiagnosticWarning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_sniff_warning: Option<DiagnosticWarning>,
    pub lan_ipv4_cidrs: Vec<String>,
    pub lan_ipv6_cidrs: Vec<String>,
    pub dns_bypass_gids: Vec<u32>,
    pub fakeip_ipv4: Vec<String>,
    #[serde(default)]
    pub fakeip_ipv6: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_api_port: Option<u16>,
    pub clash_api_protected: bool,
    pub web_port_protected: bool,
    pub capture_intent: CaptureIntentSummary,
}

pub struct GatewayDiagnosticsInput<'a> {
    pub config: &'a GatewayConfig,
    pub web_settings: &'a WebSettings,
    pub runtime_json: Option<&'a Value>,
    pub network_capture_active: bool,
}

pub fn missing_sniff_diagnostic(runtime_json: Option<&Value>) -> Option<DiagnosticWarning> {
    let config = runtime_json?;
    if has_sniff_rule(config) {
        return None;
    }
    Some(DiagnosticWarning {
        message: "sing-box runtime config route.rules has no action=\"sniff\" rule; domain routing and FakeIP reversal may be incomplete".to_string(),
        fix_command: None,
    })
}

/// Collects structured host and network diagnostics for both `canto status` and
/// `GET /api/gateway/status`. Call via `tokio::task::spawn_blocking` inside async handlers.
pub fn collect_gateway_diagnostics(
    input: GatewayDiagnosticsInput<'_>,
) -> GatewayDiagnosticsSnapshot {
    let hints = input
        .runtime_json
        .map(extract_runtime_network_hints)
        .unwrap_or_default();
    let clash_api_protected = input.network_capture_active && hints.clash_api_port.is_some();
    let web_port_protected =
        input.network_capture_active && protected_web_port(input.web_settings).is_some();
    let lan_ipv4_cidrs = resolve_lan_cidrs(&input.config.network.lan_cidrs).unwrap_or_default();
    let lan_ipv6_cidrs =
        resolve_lan_ipv6_cidrs(&input.config.network.lan_ipv6_cidrs).unwrap_or_default();
    let dns_bypass_gids = resolve_dns_bypass_gids(&input.config.network.dns_bypass_gids);

    GatewayDiagnosticsSnapshot {
        nft_available: is_command_available("nft"),
        ip_available: is_command_available("ip"),
        fw4_syn_flood_warning: check_fw4_syn_flood_diagnostic(input.config.network.fwmark),
        br_netfilter_warning: check_bridge_nf_tproxy_diagnostic(
            input.config.network.lan,
            input.config.network.docker,
            input.config.network.ipv6,
        ),
        ipv6_forwarding_warning: check_ipv6_forwarding_diagnostic(
            input.config.network.ipv6,
            input.config.network.lan,
            input.config.network.docker,
        ),
        missing_sniff_warning: missing_sniff_diagnostic(input.runtime_json),
        lan_ipv4_cidrs,
        lan_ipv6_cidrs,
        dns_bypass_gids,
        fakeip_ipv4: hints.fakeip_ipv4,
        fakeip_ipv6: hints.fakeip_ipv6,
        clash_api_port: hints.clash_api_port,
        clash_api_protected,
        web_port_protected,
        capture_intent: CaptureIntentSummary {
            enabled: input.config.network.enabled,
            ipv6: input.config.network.ipv6,
            lan: input.config.network.lan,
            local: input.config.network.local,
            docker: input.config.network.docker,
            tcp: input.config.network.tcp,
            udp: input.config.network.udp,
            ports: input.config.network.ports.clone(),
            bypass_cn: input.config.network.bypass_cn,
        },
    }
}

fn is_command_available(name: &str) -> bool {
    let mut dirs = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    #[cfg(target_os = "linux")]
    {
        for fallback in ["/usr/sbin", "/sbin", "/usr/bin", "/bin"] {
            dirs.push(std::path::PathBuf::from(fallback));
        }
    }
    dirs.into_iter()
        .any(|dir| is_executable_file(&dir.join(name)))
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::host::{build_bridge_nf_tproxy_warning, build_fw4_syn_flood_warning};
    use serde_json::json;

    #[test]
    fn test_gateway_diagnostics_snapshot_camelcase_and_protection_flags() {
        let mut cfg = GatewayConfig::default_for_work_dir(Path::new("/tmp/canto-diag-test"));
        cfg.network.enabled = true;
        cfg.network.ipv6 = Ipv6Policy::Tproxy;
        cfg.network.lan = true;
        cfg.network.local = false;
        cfg.network.docker = true;
        cfg.network.tcp = true;
        cfg.network.udp = true;
        cfg.network.ports = PortsFilter::Custom(vec![80, 443]);
        cfg.network.bypass_cn = true;
        cfg.network.lan_cidrs = vec!["192.168.10.0/24".to_string()];
        cfg.network.lan_ipv6_cidrs = vec!["2001:db8:1::/64".to_string()];

        let web = WebSettings {
            enabled: true,
            studio: false,
            gateway: true,
            wan_access: false,
            listen: "0.0.0.0:5800".to_string(),
            ..WebSettings::default()
        };

        let runtime_json = json!({
            "dns": {
                "servers": [
                    { "type": "fakeip", "inet4_range": "198.18.0.0/15", "inet6_range": "fc00::/18" }
                ]
            },
            "experimental": {
                "clash_api": { "external_controller": "0.0.0.0:9090" }
            },
            "route": { "rules": [] }
        });

        let snap = collect_gateway_diagnostics(GatewayDiagnosticsInput {
            config: &cfg,
            web_settings: &web,
            runtime_json: Some(&runtime_json),
            network_capture_active: true,
        });

        let value = serde_json::to_value(&snap).unwrap();
        assert_eq!(value["fakeipIpv4"], json!(["198.18.0.0/15"]));
        assert_eq!(value["fakeipIpv6"], json!(["fc00::/18"]));
        assert_eq!(value["clashApiPort"], 9090);
        assert_eq!(value["clashApiProtected"], true);
        assert_eq!(value["webPortProtected"], true);
        assert_eq!(value["lanIpv4Cidrs"], json!(["192.168.10.0/24"]));
        assert_eq!(
            value["lanIpv6Cidrs"],
            json!(["fe80::/10", "fc00::/7", "2001:db8:1::/64"])
        );
        assert!(value["missingSniffWarning"]["message"].is_string());
        assert_eq!(
            value["captureIntent"],
            json!({
                "enabled": true,
                "ipv6": "tproxy",
                "lan": true,
                "local": false,
                "docker": true,
                "tcp": true,
                "udp": true,
                "ports": [80, 443],
                "bypassCn": true
            })
        );
    }

    #[test]
    fn test_diagnostic_warnings_include_copyable_fix_commands() {
        let fw4 = build_fw4_syn_flood_warning(0x67891);
        assert!(fw4.message.contains("0x00067891"));
        let fw4_cmd = fw4.fix_command.as_deref().unwrap();
        assert!(fw4_cmd.contains("90-canto.nft"));
        assert!(fw4_cmd.contains("0x00067891"));
        assert!(fw4_cmd.contains("fw4 reload"));

        let br_global = build_bridge_nf_tproxy_warning(&["br-lan".to_string()], true);
        assert!(br_global.message.contains("br-lan"));
        let br_cmd = br_global.fix_command.as_deref().unwrap();
        assert!(br_cmd.contains("bridge-nf-call-iptables = 0"));
        assert!(br_cmd.contains("sysctl -p"));

        let br_per_bridge = build_bridge_nf_tproxy_warning(&["br-lan".to_string()], false);
        assert_eq!(
            br_per_bridge.fix_command.as_deref(),
            Some("ip link set br-lan type bridge nf_call_iptables 0")
        );
    }
}
