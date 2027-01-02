use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

use crate::config::{NetworkSettings, SingBoxSettings};
use crate::error::{CantoError, Result};

const MIXED_IN: &str = "mixed-in";
const TPROXY_IN: &str = "tproxy-in";
const DNS_IN: &str = "dns-in";
const CANTO_HOSTS_TAG: &str = "canto-hosts";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayOptions {
    pub hosts_enabled: bool,
    pub hosts_paths: Vec<PathBuf>,
    pub clash_api_listen: Option<String>,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        Self::from_singbox(&SingBoxSettings::default())
    }
}

impl OverlayOptions {
    pub fn from_singbox(singbox: &SingBoxSettings) -> Self {
        Self {
            hosts_enabled: singbox.hosts_enabled,
            hosts_paths: singbox.hosts_paths.clone(),
            clash_api_listen: singbox.clash_api_listen.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeNetworkHints {
    pub fakeip_ipv4: Vec<String>,
    pub fakeip_ipv6: Vec<String>,
    pub clash_api_port: Option<u16>,
}

/// Extracts nft-relevant runtime facts from an overlayed sing-box config JSON.
pub fn extract_runtime_network_hints(config: &Value) -> RuntimeNetworkHints {
    let mut fakeip_ipv4 = Vec::new();
    let mut fakeip_ipv6 = Vec::new();
    if let Some(servers) = config
        .get("dns")
        .and_then(|dns| dns.get("servers"))
        .and_then(Value::as_array)
    {
        for server in servers {
            if server.get("type").and_then(Value::as_str) != Some("fakeip") {
                continue;
            }
            if let Some(range) = server.get("inet4_range").and_then(Value::as_str) {
                let trimmed = range.trim();
                if crate::config::cidr::is_ipv4_cidr(trimmed)
                    && !fakeip_ipv4.iter().any(|existing| existing == trimmed)
                {
                    fakeip_ipv4.push(trimmed.to_string());
                }
            }
            if let Some(range) = server.get("inet6_range").and_then(Value::as_str)
                && let Some(normalized) = crate::config::cidr::normalize_ipv6_cidr(range)
                && !normalized.ends_with("/0")
                && !fakeip_ipv6.iter().any(|existing| existing == &normalized)
            {
                fakeip_ipv6.push(normalized);
            }
        }
    }

    let clash_api_port = config
        .get("experimental")
        .and_then(|exp| exp.get("clash_api"))
        .and_then(|api| api.get("external_controller"))
        .and_then(Value::as_str)
        .and_then(|addr| parse_listen_port(addr).ok());

    RuntimeNetworkHints {
        fakeip_ipv4,
        fakeip_ipv6,
        clash_api_port,
    }
}

/// Validates and extracts a non-zero TCP/UDP port from a listen address
/// such as `0.0.0.0:9090`, `[::]:9090`, `127.0.0.1:9090`, or `:9090`.
pub fn parse_listen_port(addr: &str) -> Result<u16> {
    let trimmed = addr.trim();
    if trimmed.is_empty() {
        return Err(CantoError::Config(
            "listen address must not be empty".to_string(),
        ));
    }
    let port_str = if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((_host, port)) = rest.split_once("]:") else {
            return Err(CantoError::Config(format!(
                "invalid IPv6 listen address '{trimmed}'; expected '[addr]:port'"
            )));
        };
        port
    } else if let Some(port) = trimmed.strip_prefix(':') {
        port
    } else {
        let Some((host, port)) = trimmed.rsplit_once(':') else {
            return Err(CantoError::Config(format!(
                "invalid listen address '{trimmed}'; expected 'host:port' or ':port'"
            )));
        };
        if host.is_empty() || host.contains(':') {
            return Err(CantoError::Config(format!(
                "invalid listen address '{trimmed}'; wrap IPv6 hosts in brackets"
            )));
        }
        port
    };

    let port = port_str.parse::<u16>().map_err(|_| {
        CantoError::Config(format!("invalid port '{port_str}' in address '{trimmed}'"))
    })?;
    if port == 0 {
        return Err(CantoError::Config(format!(
            "port must be non-zero in address '{trimmed}'"
        )));
    }
    Ok(port)
}

/// Returns whether `route.rules` includes any rule with `action == "sniff"`.
pub fn has_sniff_rule(config: &Value) -> bool {
    config
        .get("route")
        .and_then(|route| route.get("rules"))
        .and_then(Value::as_array)
        .is_some_and(|rules| {
            rules
                .iter()
                .any(|rule| rule.get("action").and_then(Value::as_str) == Some("sniff"))
        })
}

/// Reads and parses a runtime JSON file, returning `None` if missing or unreadable/invalid.
pub fn read_runtime_json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Loads a complete sing-box JSON object from a local source file.
pub fn load_source(path: &Path) -> Result<Value> {
    if path.as_os_str().is_empty() {
        return Err(CantoError::Config(
            "sing-box source is required (singbox.source in work_dir/gateway.json)".to_string(),
        ));
    }

    let content = fs::read_to_string(path).map_err(|e| {
        CantoError::Config(format!(
            "Failed to read source config '{}': {e}",
            path.display()
        ))
    })?;

    let value: Value = serde_json::from_str(&content).map_err(|e| {
        CantoError::Config(format!(
            "Source config '{}' is not valid JSON: {e}",
            path.display()
        ))
    })?;

    if !value.is_object() {
        return Err(CantoError::Config(format!(
            "Source config '{}' must be a JSON object",
            path.display()
        )));
    }

    Ok(value)
}

/// Writes pretty-printed JSON to `output_path`, creating parent directories as needed.
pub fn write_runtime_config(value: &Value, output_path: &Path) -> Result<()> {
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            CantoError::Io(std::io::Error::new(
                e.kind(),
                format!("Failed to create directory '{}': {e}", parent.display()),
            ))
        })?;
    }

    let mut formatted = serde_json::to_string_pretty(value)?;
    if !formatted.ends_with('\n') {
        formatted.push('\n');
    }
    let tmp_name = format!(
        ".{}.next",
        output_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json")
    );
    let tmp_path = output_path.with_file_name(tmp_name);
    let write_res = (|| -> Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(formatted.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, output_path)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    info!(
        "Wrote runtime sing-box configuration to {}",
        output_path.display()
    );
    Ok(())
}

/// Overlays gateway inbounds, routing fields, local hosts DNS, and optional clash_api listener.
///
/// Keeps outbounds, endpoints, log, and route分流 rules untouched.
pub fn apply_runtime_overlay(
    mut config: Value,
    network: &NetworkSettings,
    options: &OverlayOptions,
) -> Result<Value> {
    if !config.is_object() {
        return Err(CantoError::Config(
            "sing-box source must be a JSON object".to_string(),
        ));
    }
    network.validate()?;
    apply_tproxy_overlay(&mut config, network)?;
    if !has_sniff_rule(&config) {
        warn!(
            "source config route.rules has no action=\"sniff\" rule; domain routing and FakeIP reversal may be incomplete"
        );
    }
    inject_hosts_dns_if_needed(&mut config, options)?;
    override_clash_api_listen(&mut config, options)?;
    Ok(config)
}

fn apply_tproxy_overlay(config: &mut Value, network: &NetworkSettings) -> Result<()> {
    config["inbounds"] = tproxy_inbounds(network);
    ensure_route_object(config)?;
    config["route"]["default_mark"] = json!(network.routing_mark);
    config["route"]["auto_detect_interface"] = json!(false);
    insert_dns_in_hijack_if_missing(config)?;
    Ok(())
}

fn tproxy_inbounds(network: &NetworkSettings) -> Value {
    json!([
        {
            "type": "mixed",
            "tag": MIXED_IN,
            "listen": "::",
            "listen_port": network.mixed_port
        },
        {
            "type": "tproxy",
            "tag": TPROXY_IN,
            "listen": "::",
            "listen_port": network.tproxy_port
        },
        {
            "type": "direct",
            "tag": DNS_IN,
            "listen": "::",
            "listen_port": network.dns_port
        }
    ])
}

fn inject_hosts_dns_if_needed(config: &mut Value, options: &OverlayOptions) -> Result<()> {
    if !options.hosts_enabled {
        return Ok(());
    }
    let paths: Vec<String> = options
        .hosts_paths
        .iter()
        .map(|p| p.to_string_lossy().trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if paths.is_empty() {
        return Ok(());
    }

    let Some(dns) = config.get_mut("dns").and_then(Value::as_object_mut) else {
        return Ok(());
    };

    if !dns.contains_key("servers") {
        dns.insert("servers".to_string(), Value::Array(Vec::new()));
    }
    let servers = dns
        .get_mut("servers")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| CantoError::Config("source dns.servers must be an array".to_string()))?;

    let already_has_hosts = servers.iter().any(|server| {
        server.get("type").and_then(Value::as_str) == Some("hosts")
            || server.get("tag").and_then(Value::as_str) == Some(CANTO_HOSTS_TAG)
    });
    if already_has_hosts {
        return Ok(());
    }

    servers.push(json!({
        "type": "hosts",
        "tag": CANTO_HOSTS_TAG,
        "path": paths,
    }));

    if !dns.contains_key("rules") {
        dns.insert("rules".to_string(), Value::Array(Vec::new()));
    }
    let rules = dns
        .get_mut("rules")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| CantoError::Config("source dns.rules must be an array".to_string()))?;

    rules.insert(
        0,
        json!({
            "preferred_by": [CANTO_HOSTS_TAG],
            "server": CANTO_HOSTS_TAG,
        }),
    );
    Ok(())
}

fn override_clash_api_listen(config: &mut Value, options: &OverlayOptions) -> Result<()> {
    let Some(raw) = options.clash_api_listen.as_deref() else {
        return Ok(());
    };
    let addr = raw.trim();
    if addr.is_empty() {
        return Ok(());
    }
    parse_listen_port(addr)?;

    let root = config
        .as_object_mut()
        .ok_or_else(|| CantoError::Config("sing-box source must be a JSON object".to_string()))?;
    if !root.contains_key("experimental") {
        root.insert("experimental".to_string(), json!({}));
    }
    let exp = root
        .get_mut("experimental")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| {
            CantoError::Config("source experimental must be a JSON object".to_string())
        })?;

    if !exp.contains_key("clash_api") {
        exp.insert("clash_api".to_string(), json!({}));
    }
    let clash_api = exp
        .get_mut("clash_api")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| {
            CantoError::Config("source experimental.clash_api must be a JSON object".to_string())
        })?;
    clash_api.insert("external_controller".to_string(), json!(addr));
    Ok(())
}

fn ensure_route_object(config: &mut Value) -> Result<()> {
    match config.get("route") {
        Some(Value::Object(_)) => Ok(()),
        Some(_) => Err(CantoError::Config(
            "source route must be a JSON object when present".to_string(),
        )),
        None => {
            config["route"] = json!({});
            Ok(())
        }
    }
}

fn insert_dns_in_hijack_if_missing(config: &mut Value) -> Result<()> {
    let already_present = config
        .get("route")
        .and_then(|route| route.get("rules"))
        .and_then(Value::as_array)
        .is_some_and(|rules| rules.iter().any(is_dns_in_hijack));

    if already_present {
        return Ok(());
    }

    let rules = route_rules_mut(config)?;
    rules.insert(
        0,
        json!({
            "inbound": [DNS_IN],
            "action": "hijack-dns"
        }),
    );
    Ok(())
}

fn route_rules_mut(config: &mut Value) -> Result<&mut Vec<Value>> {
    let route = config
        .get_mut("route")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| CantoError::Config("route must be a JSON object".to_string()))?;

    if !route.get("rules").is_some_and(Value::is_array) {
        route.insert("rules".to_string(), Value::Array(Vec::new()));
    }

    route
        .get_mut("rules")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| CantoError::Config("route.rules must be an array".to_string()))
}

fn is_dns_in_hijack(rule: &Value) -> bool {
    let is_hijack = rule
        .get("action")
        .and_then(Value::as_str)
        .is_some_and(|action| action == "hijack-dns");
    if !is_hijack {
        return false;
    }

    match rule.get("inbound") {
        Some(Value::String(tag)) => tag == DNS_IN,
        Some(Value::Array(tags)) => tags.iter().any(|tag| tag.as_str() == Some(DNS_IN)),
        _ => false,
    }
}

#[cfg(test)]
fn is_cnip_rule(rule: &Value) -> bool {
    match rule.get("rule_set") {
        Some(Value::String(tag)) => tag == "cnip",
        Some(Value::Array(tags)) => tags.len() == 1 && tags[0].as_str() == Some("cnip"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::NetworkSettings;
    use serde_json::json;

    fn overlay(source: Value) -> Value {
        apply_runtime_overlay(
            source,
            &NetworkSettings::default(),
            &OverlayOptions::default(),
        )
        .unwrap()
    }

    fn cnip_source() -> Value {
        json!({
            "inbounds": [{
                "type": "tun",
                "tag": "tun-in",
                "interface_name": "sing-box-utun",
                "address": ["192.168.255.1/30"],
                "auto_route": true,
                "strict_route": true
            }],
            "outbounds": [{ "tag": "直连", "type": "direct" }],
            "route": {
                "rule_set": [{
                    "tag": "cnip",
                    "type": "inline",
                    "rules": [{ "ip_cidr": ["1.2.3.3/32"] }]
                }],
                "rules": [
                    { "ip_cidr": ["192.168.5.0/24"], "outbound": "ts-ep" },
                    { "action": "sniff" },
                    { "rule_set": ["private"], "outbound": "直连" },
                    { "rule_set": ["cnip"], "outbound": "直连" },
                    { "rule_set": ["cn"], "outbound": "直连" }
                ]
            }
        })
    }

    #[test]
    fn test_replaces_tun_inbound_with_tproxy_set() {
        let config = overlay(json!({
            "inbounds": [
                {
                    "type": "tun",
                    "tag": "tun-in",
                    "auto_route": true
                }
            ],
            "outbounds": [{ "tag": "直连", "type": "direct" }]
        }));
        let inbounds = config["inbounds"].as_array().unwrap();
        assert_eq!(inbounds.len(), 3);
        assert_eq!(inbounds[0]["tag"], MIXED_IN);
        assert_eq!(inbounds[0]["type"], "mixed");
        assert_eq!(inbounds[0]["listen"], "::");
        assert_eq!(inbounds[0]["listen_port"], 7890);
        assert_eq!(inbounds[1]["tag"], TPROXY_IN);
        assert_eq!(inbounds[1]["type"], "tproxy");
        assert_eq!(inbounds[1]["listen"], "::");
        assert_eq!(inbounds[1]["listen_port"], 7893);
        assert!(inbounds[1].get("network").is_none());
        assert_eq!(inbounds[2]["tag"], DNS_IN);
        assert_eq!(inbounds[2]["type"], "direct");
        assert_eq!(inbounds[2]["listen"], "::");
        assert_eq!(inbounds[2]["listen_port"], 1053);
        assert!(inbounds.iter().all(|inbound| inbound["tag"] != "tun-in"));
        assert_eq!(config["route"]["default_mark"], 0x67890);
        assert_eq!(config["route"]["auto_detect_interface"], false);
    }

    #[test]
    fn test_bypass_cn_does_not_require_or_rewrite_source_cnip() {
        let with_cnip = overlay(cnip_source());
        let rules = with_cnip["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(is_cnip_rule));
        assert!(!rules.iter().any(|rule| {
            is_cnip_rule(rule) && rule.get("action").and_then(Value::as_str) == Some("bypass")
        }));

        apply_runtime_overlay(
            json!({ "outbounds": [{ "tag": "直连", "type": "direct" }] }),
            &NetworkSettings::default(),
            &OverlayOptions::default(),
        )
        .unwrap();
    }

    #[test]
    fn test_preserves_non_inbound_fields() {
        let source = json!({
            "log": { "level": "warn" },
            "dns": { "final": "dns_direct" },
            "inbounds": [{ "type": "tun", "tag": "tun-in" }],
            "outbounds": [{ "tag": "直连", "type": "direct" }],
            "endpoints": [{ "type": "tailscale", "tag": "ts-ep" }],
            "experimental": {
                "clash_api": {
                    "external_controller": "127.0.0.1:9090"
                }
            },
            "route": {
                "final": "默认策略",
                "rules": [{ "protocol": "dns", "action": "hijack-dns" }]
            }
        });

        let config = overlay(source);
        assert_eq!(config["log"]["level"], "warn");
        assert_eq!(config["dns"]["final"], "dns_direct");
        assert_eq!(config["outbounds"][0]["tag"], "直连");
        assert_eq!(config["endpoints"][0]["tag"], "ts-ep");
        assert_eq!(
            config["experimental"]["clash_api"]["external_controller"],
            "127.0.0.1:9090"
        );
        assert_eq!(config["route"]["final"], "默认策略");
        assert!(
            config["route"]["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|rule| rule.get("protocol") == Some(&json!("dns")))
        );
    }

    #[test]
    fn test_writes_default_mark_and_disables_auto_detect() {
        let config = overlay(json!({
            "inbounds": [],
            "route": {
                "final": "默认策略",
                "auto_detect_interface": true
            }
        }));

        assert_eq!(config["route"]["default_mark"], 0x67890);
        assert_eq!(config["route"]["auto_detect_interface"], false);
        assert_eq!(config["route"]["final"], "默认策略");
    }

    #[test]
    fn test_creates_route_when_missing() {
        let config = overlay(json!({
            "outbounds": [{ "tag": "直连", "type": "direct" }]
        }));

        assert_eq!(config["route"]["default_mark"], 0x67890);
        assert_eq!(config["route"]["auto_detect_interface"], false);
        assert_eq!(config["route"]["rules"][0]["action"], "hijack-dns");
        assert_eq!(config["route"]["rules"][0]["inbound"][0], DNS_IN);
    }

    #[test]
    fn test_inserts_hijack_dns_at_head_when_missing() {
        let config = overlay(json!({
            "route": {
                "rules": [
                    { "protocol": "bittorrent", "outbound": "直连" }
                ]
            }
        }));

        let rules = config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0]["action"], "hijack-dns");
        assert_eq!(rules[0]["inbound"][0], DNS_IN);
        assert_eq!(rules[1]["protocol"], "bittorrent");
    }

    #[test]
    fn test_does_not_duplicate_existing_dns_in_hijack() {
        let config = overlay(json!({
            "route": {
                "rules": [
                    {
                        "inbound": ["dns-in", "other-in"],
                        "action": "hijack-dns"
                    }
                ]
            }
        }));

        let rules = config["route"]["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0]["inbound"][0], DNS_IN);
    }

    #[test]
    fn test_load_and_write_same_path_does_not_clobber_source_before_read() {
        let path = std::env::temp_dir().join(format!(
            "canto_overlay_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(
            &path,
            r#"{"inbounds":[{"type":"tun","tag":"tun-in"}],"outbounds":[{"tag":"直连","type":"direct"}]}"#,
        )
        .unwrap();

        let source = load_source(&path).unwrap();
        let overlayed = apply_runtime_overlay(
            source,
            &NetworkSettings::default(),
            &OverlayOptions::default(),
        )
        .unwrap();
        write_runtime_config(&overlayed, &path).unwrap();

        let roundtrip: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        fs::remove_file(&path).ok();

        assert_eq!(roundtrip["inbounds"][0]["tag"], MIXED_IN);
        assert_eq!(roundtrip["inbounds"][1]["tag"], TPROXY_IN);
        assert_eq!(roundtrip["outbounds"][0]["tag"], "直连");
        assert_eq!(roundtrip["route"]["default_mark"], 0x67890);
    }

    #[test]
    fn test_load_source_rejects_missing_and_non_object() {
        let err = load_source(Path::new("")).unwrap_err().to_string();
        assert!(err.contains("source is required"));

        let missing = load_source(Path::new("/tmp/canto-does-not-exist.json"))
            .unwrap_err()
            .to_string();
        assert!(missing.contains("Failed to read source config"));

        let path =
            std::env::temp_dir().join(format!("canto_overlay_array_{}.json", std::process::id()));
        fs::write(&path, "[1, 2, 3]").unwrap();
        let err = load_source(&path).unwrap_err().to_string();
        fs::remove_file(&path).ok();
        assert!(err.contains("must be a JSON object"));
    }

    #[test]
    fn test_injects_canto_hosts_dns_and_skips_when_present_or_disabled() {
        let source = json!({
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "https", "server": "doh.pub" }],
                "rules": [{ "rule_set": ["cn"], "server": "dns_direct" }]
            }
        });
        let config = overlay(source.clone());
        let servers = config["dns"]["servers"].as_array().unwrap();
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[1]["type"], "hosts");
        assert_eq!(servers[1]["tag"], CANTO_HOSTS_TAG);
        assert_eq!(servers[1]["path"], json!(["/etc/hosts"]));

        let rules = config["dns"]["rules"].as_array().unwrap();
        assert_eq!(rules[0]["preferred_by"], json!([CANTO_HOSTS_TAG]));
        assert_eq!(rules[0]["server"], CANTO_HOSTS_TAG);
        assert_eq!(rules[1]["server"], "dns_direct");

        // Disabled skips injection
        let disabled = apply_runtime_overlay(
            source.clone(),
            &NetworkSettings::default(),
            &OverlayOptions {
                hosts_enabled: false,
                ..OverlayOptions::default()
            },
        )
        .unwrap();
        assert_eq!(disabled["dns"]["servers"].as_array().unwrap().len(), 1);

        // Existing hosts server skips injection
        let already = json!({
            "dns": {
                "servers": [{ "tag": "my-hosts", "type": "hosts", "path": ["/tmp/h"] }],
                "rules": []
            }
        });
        let untouched = overlay(already);
        assert_eq!(untouched["dns"]["servers"].as_array().unwrap().len(), 1);
        assert_eq!(untouched["dns"]["servers"][0]["tag"], "my-hosts");
        assert!(untouched["dns"]["rules"].as_array().unwrap().is_empty());
    }

    #[test]
    fn test_clash_api_listen_override_and_validation() {
        let config = apply_runtime_overlay(
            json!({
                "experimental": {
                    "clash_api": { "external_controller": "127.0.0.1:9090" }
                }
            }),
            &NetworkSettings::default(),
            &OverlayOptions {
                clash_api_listen: Some("0.0.0.0:9999".to_string()),
                ..OverlayOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            config["experimental"]["clash_api"]["external_controller"],
            "0.0.0.0:9999"
        );

        let err = apply_runtime_overlay(
            json!({}),
            &NetworkSettings::default(),
            &OverlayOptions {
                clash_api_listen: Some("bad-addr".to_string()),
                ..OverlayOptions::default()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("invalid listen address"));
    }

    #[test]
    fn test_extract_runtime_network_hints_and_parse_listen_port() {
        let config = json!({
            "dns": {
                "servers": [
                    { "type": "fakeip", "tag": "f1", "inet4_range": "198.18.0.0/16", "inet6_range": "FC00:0000::/18" },
                    { "type": "fakeip", "tag": "f2", "inet4_range": "198.18.0.0/16", "inet6_range": "fc00::/18" },
                    { "type": "fakeip", "tag": "f3", "inet4_range": "198.19.0.0/16", "inet6_range": "fd00:1234::1/64" },
                    { "type": "fakeip", "tag": "bad", "inet4_range": "not-cidr", "inet6_range": "198.18.0.0/16" },
                    { "type": "fakeip", "tag": "zero", "inet6_range": "::/0" },
                    { "type": "https", "tag": "h", "inet4_range": "1.1.1.0/24", "inet6_range": "fc00:99::/64" }
                ]
            },
            "experimental": {
                "clash_api": { "external_controller": "[::]:9090" }
            },
            "route": {
                "rules": [{ "action": "sniff" }]
            }
        });
        let hints = extract_runtime_network_hints(&config);
        assert_eq!(hints.fakeip_ipv4, vec!["198.18.0.0/16", "198.19.0.0/16"]);
        assert_eq!(hints.fakeip_ipv6, vec!["fc00::/18", "fd00:1234::/64"]);
        assert_eq!(hints.clash_api_port, Some(9090));
        assert!(has_sniff_rule(&config));
        assert!(!has_sniff_rule(&json!({ "route": { "rules": [] } })));

        assert_eq!(parse_listen_port("0.0.0.0:9090").unwrap(), 9090);
        assert_eq!(parse_listen_port("127.0.0.1:9091").unwrap(), 9091);
        assert_eq!(parse_listen_port("[::]:9092").unwrap(), 9092);
        assert_eq!(parse_listen_port(":9093").unwrap(), 9093);
        assert!(parse_listen_port("0.0.0.0:0").is_err());
        assert!(parse_listen_port("::1:9090").is_err());
        assert!(parse_listen_port("").is_err());
    }
}
