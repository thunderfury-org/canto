use super::*;
use crate::config::{MarkMatch, NetworkSettings, PortsFilter, RuntimeNetworkHints};

fn ruleset() -> String {
    NftablesManager::new(&NetworkSettings::default()).generate_ruleset()
}

fn assert_no_bridge_glob(rules: &str) {
    assert!(!rules.contains("br-*"));
}

#[test]
fn test_generates_default_intent_rules() {
    let rules = ruleset();
    let defaults = NetworkSettings::default();
    let fwmark = defaults.fwmark;
    let routing_mark = defaults.routing_mark;

    assert_ne!(fwmark, routing_mark);
    assert!(rules.contains("set reserved_ipv4"));
    assert!(rules.contains("set lan_ipv4"));
    assert!(rules.contains("set lan_ipv6"));
    assert!(rules.contains("auto-merge"));
    assert!(rules.contains("set proxy_ports"));
    assert!(rules.contains("chain dns_prerouting_redirect"));
    assert!(rules.contains("chain tproxy_prerouting_capture"));
    assert!(rules.contains("chain dns_prerouting"));
    assert!(rules.contains("chain dns_output"));
    assert!(rules.contains("chain tproxy_prerouting"));
    assert!(rules.contains("chain tproxy_output"));
    assert!(rules.contains("chain tproxy_mark_out"));
    assert!(rules.contains("chain input_protect"));

    // Positive matching for LAN IPv4 and IPv6 DNS; docker0 not hijacked by default.
    assert!(rules.contains("ip saddr @lan_ipv4 goto dns_prerouting_redirect"));
    assert!(rules.contains("ip6 saddr @lan_ipv6 goto dns_prerouting_redirect"));
    assert!(rules.contains("ip saddr @lan_ipv4 goto tproxy_prerouting_capture"));
    assert!(!rules.contains(r#"iifname "docker0""#));
    assert_no_bridge_glob(&rules);

    // TCP only by default (udp = false)
    assert!(rules.contains(&format!(
        "meta l4proto tcp th dport @proxy_ports tproxy to :7893 meta mark set {fwmark} accept"
    )));
    assert!(rules.contains(&format!(
        "meta l4proto tcp th dport @proxy_ports meta mark set {fwmark}"
    )));
    assert!(rules.contains(&format!(
        "meta mark {fwmark} meta l4proto tcp tproxy to :7893 accept"
    )));

    // DNS redirect covers IPv4 and IPv6 (no meta nfproto ipv6 return in DNS chains)
    let dns_pre = rules.split("chain tproxy_prerouting").next().unwrap();
    assert!(!dns_pre.contains("meta nfproto ipv6 return"));
    assert!(rules.contains("meta l4proto { tcp, udp } th dport 53 redirect to :1053"));
    assert!(rules.contains("meta l4proto { tcp, udp } th dport 53 return"));

    // Protection allows LAN IPv4/IPv6, not docker
    assert!(rules.contains("ip saddr @lan_ipv4 accept"));
    assert!(rules.contains("ip6 saddr @lan_ipv6 accept"));
    assert!(!rules.contains(r#"iifname "docker0" accept"#));
}

#[test]
fn test_generates_all_ports_and_udp_when_configured() {
    let settings = NetworkSettings {
        tcp: true,
        udp: true,
        ports: PortsFilter::All,
        ..NetworkSettings::default()
    };
    let rules = NftablesManager::new(&settings).generate_ruleset();

    assert!(!rules.contains("set proxy_ports"));
    assert!(!rules.contains("th dport @proxy_ports"));
    assert!(rules.contains(&format!(
        "meta l4proto {{ tcp, udp }} tproxy to :7893 meta mark set {} accept",
        settings.fwmark
    )));
    assert!(rules.contains(&format!(
        "meta l4proto {{ tcp, udp }} meta mark set {}",
        settings.fwmark
    )));
    assert!(rules.contains(&format!(
        "meta mark {} meta l4proto {{ tcp, udp }} tproxy to :7893 accept",
        settings.fwmark
    )));
}

#[test]
fn test_generates_custom_ports() {
    let settings = NetworkSettings {
        ports: PortsFilter::Custom(vec![80, 443, 8080]),
        ..NetworkSettings::default()
    };
    let rules = NftablesManager::new(&settings).generate_ruleset();

    assert!(rules.contains("set proxy_ports"));
    assert!(rules.contains("elements = { 80, 443, 8080 }"));
    assert!(rules.contains("meta l4proto tcp th dport @proxy_ports tproxy to :7893"));
}

#[test]
fn test_enables_docker0_and_custom_docker_cidrs() {
    let settings = NetworkSettings {
        docker: true,
        lan: true,
        ..NetworkSettings::default()
    };
    let rules = NftablesManager::new(&settings).generate_ruleset();
    assert!(rules.contains(r#"iifname "docker0" goto tproxy_prerouting_capture"#));
    assert!(rules.contains(r#"iifname "docker0" goto dns_prerouting_redirect"#));
    assert!(rules.contains(r#"iifname "docker0" accept"#));
    assert!(!rules.contains("set docker_ipv4"));
    assert_no_bridge_glob(&rules);

    let custom = NetworkSettings {
        docker: true,
        lan: false,
        docker_cidrs: vec!["172.17.0.0/16".to_string(), "172.20.0.0/16".to_string()],
        ..NetworkSettings::default()
    };
    let custom_rules = NftablesManager::new(&custom).generate_ruleset();
    assert!(custom_rules.contains("set docker_ipv4"));
    assert!(custom_rules.contains("172.17.0.0/16"));
    assert!(custom_rules.contains("172.20.0.0/16"));
    assert!(custom_rules.contains("ip saddr @docker_ipv4 goto tproxy_prerouting_capture"));
    assert!(custom_rules.contains("ip saddr @docker_ipv4 goto dns_prerouting_redirect"));
    assert!(custom_rules.contains("ip saddr @docker_ipv4 accept"));
    assert!(!custom_rules.contains(r#"iifname "docker0""#));
    assert!(!custom_rules.contains("ip saddr @lan_ipv4"));
    assert!(!custom_rules.contains("set lan_ipv6"));
}

#[test]
fn test_fakeip_captured_before_reserved_cnip_and_ports() {
    let assets = ResolvedNetworkAssets {
        cnip: vec!["1.1.8.0/24".to_string()],
        hints: RuntimeNetworkHints {
            fakeip_ipv4: vec!["198.18.0.0/16".to_string()],
            clash_api_port: None,
        },
        ..ResolvedNetworkAssets::default()
    };
    let rules = NftablesManager::new(&NetworkSettings::default())
        .with_assets(&assets)
        .generate_ruleset();

    assert!(rules.contains("set fakeip_ipv4"));
    assert!(rules.contains("198.18.0.0/16"));

    let capture = rules
        .split("chain tproxy_prerouting_capture")
        .nth(1)
        .unwrap()
        .split("\n    }")
        .next()
        .unwrap();
    let fakeip_pos = capture.find("ip daddr @fakeip_ipv4").unwrap();
    let reserved_pos = capture.find("ip daddr @reserved_ipv4 return").unwrap();
    let cnip_pos = capture.find("ip daddr @cnip return").unwrap();
    assert!(fakeip_pos < reserved_pos);
    assert!(reserved_pos < cnip_pos);

    let output = rules
        .split("chain tproxy_output")
        .nth(1)
        .unwrap()
        .split("\n    }")
        .next()
        .unwrap();
    assert!(output.contains("ip daddr @fakeip_ipv4 meta l4proto tcp meta mark set 424081 accept"));
    assert!(output.find("ip daddr @fakeip_ipv4").unwrap() < output.find("@reserved_ipv4").unwrap());
}

#[test]
fn test_dns_bypass_gids_bypass_marks_and_clash_api_protect() {
    let settings = NetworkSettings {
        bypass_marks: vec![
            MarkMatch {
                value: 0x80000,
                mask: Some(0xff0000),
            },
            MarkMatch {
                value: 0x100,
                mask: None,
            },
        ],
        ..NetworkSettings::default()
    };
    let assets = ResolvedNetworkAssets {
        lan_ipv6: vec![
            "fe80::/10".to_string(),
            "fc00::/7".to_string(),
            "2408:8266:e3a:13a0::/64".to_string(),
        ],
        dns_bypass_gids: vec![453],
        hints: RuntimeNetworkHints {
            fakeip_ipv4: Vec::new(),
            clash_api_port: Some(9090),
        },
        ..ResolvedNetworkAssets::default()
    };
    let rules = NftablesManager::new(&settings)
        .with_assets(&assets)
        .generate_ruleset();

    assert!(rules.contains("meta skgid { 453 } return"));
    assert!(rules.contains("meta mark & 0xff0000 == 0x80000 return"));
    assert!(rules.contains("meta mark 0x100 return"));
    assert!(rules.contains("2408:8266:e3a:13a0::/64"));
    assert!(rules.contains("tcp dport { 1053, 7890, 7893, 9090 } reject"));
    assert!(rules.contains("udp dport { 1053, 7890, 7893, 9090 } reject"));
}

#[test]
fn test_disables_local_output_when_configured_false() {
    let settings = NetworkSettings {
        local: false,
        ..NetworkSettings::default()
    };
    let rules = NftablesManager::new(&settings).generate_ruleset();

    assert!(rules.contains(
        r#"    chain dns_output {
        type nat hook output priority -110; policy accept;
        return
    }"#
    ));
    assert!(rules.contains(
        r#"    chain tproxy_output {
        type route hook output priority mangle - 10; policy accept;
        return
    }"#
    ));
    assert!(rules.contains(
        r#"    chain tproxy_mark_out {
        type filter hook prerouting priority mangle; policy accept;
        meta nfproto ipv6 return
        return
    }"#
    ));
}

#[test]
fn test_apply_script_uses_single_atomic_table_replacement() {
    let script = NftablesManager::new(&NetworkSettings::default()).apply_script();
    assert!(
        script.starts_with("add table inet canto\ndelete table inet canto\ntable inet canto {")
    );
}

#[test]
fn test_skips_ipv6_tproxy_and_does_not_bypass_loopback() {
    let rules = ruleset();
    assert!(rules.contains("meta nfproto ipv6 return"));
    assert!(!rules.contains("iif \"lo\" return"));
    assert!(!rules.contains("iif 'lo' return"));
    assert!(rules.contains("iif \"lo\" accept"));
}

#[test]
fn test_dump_contains_tproxy_rules() {
    let dump = NftablesManager::new(&NetworkSettings::default()).dump();
    assert!(dump.contains("tproxy to"));
    assert!(dump.contains("chain tproxy_output"));
    assert!(dump.contains("input_protect"));
    assert!(!dump.contains("masquerade"));
    assert!(!dump.contains("set cnip"));
    assert!(!dump.contains("set fakeip_ipv4"));
}

#[test]
fn test_includes_cnip_return_when_cidrs_present() {
    let assets = ResolvedNetworkAssets {
        cnip: vec!["1.1.8.0/24".to_string(), "9.9.9.10/32".to_string()],
        ..ResolvedNetworkAssets::default()
    };
    let rules = NftablesManager::new(&NetworkSettings::default())
        .with_assets(&assets)
        .generate_ruleset();
    assert!(rules.contains("set cnip"));
    assert!(rules.contains("1.1.8.0/24"));
    assert!(rules.contains("9.9.9.10/32"));
    assert_eq!(rules.matches("ip daddr @cnip return").count(), 2);
}

#[test]
fn test_web_port_protection_tcp_only_and_lan_false_safety() {
    let assets_with_web = ResolvedNetworkAssets {
        web_port: Some(5800),
        hints: RuntimeNetworkHints {
            fakeip_ipv4: Vec::new(),
            clash_api_port: Some(9090),
        },
        ..ResolvedNetworkAssets::default()
    };
    let rules = NftablesManager::new(&NetworkSettings::default())
        .with_assets(&assets_with_web)
        .generate_ruleset();
    assert!(rules.contains("tcp dport { 1053, 5800, 7890, 7893, 9090 } reject"));
    assert!(rules.contains("udp dport { 1053, 7890, 7893, 9090 } reject"));

    // When web_port is set and lan=false, emit lan_ipv6 and allow LAN IPv4/IPv6
    // ONLY to the protected Web TCP port without exposing proxy ports to LAN.
    let no_lan_settings = NetworkSettings {
        lan: false,
        local: true,
        ..NetworkSettings::default()
    };
    let no_lan_rules = NftablesManager::new(&no_lan_settings)
        .with_assets(&assets_with_web)
        .generate_ruleset();
    assert!(no_lan_rules.contains("set lan_ipv6"));
    let input_protect = no_lan_rules.split("chain input_protect").nth(1).unwrap();
    assert!(input_protect.contains("ip saddr @lan_ipv4 tcp dport 5800 accept"));
    assert!(input_protect.contains("ip6 saddr @lan_ipv6 tcp dport 5800 accept"));
    assert!(!input_protect.contains("ip saddr @lan_ipv4 accept"));
    assert!(!input_protect.contains("ip6 saddr @lan_ipv6 accept"));
    assert!(input_protect.contains("tcp dport { 1053, 5800, 7890, 7893, 9090 } reject"));

    // When wan_access=true (web_port=None), web port is omitted.
    let assets_no_web = ResolvedNetworkAssets {
        web_port: None,
        ..ResolvedNetworkAssets::default()
    };
    let wan_rules = NftablesManager::new(&NetworkSettings::default())
        .with_assets(&assets_no_web)
        .generate_ruleset();
    assert!(wan_rules.contains("tcp dport { 1053, 7890, 7893 } reject"));
    assert!(!wan_rules.contains("5800"));
}
