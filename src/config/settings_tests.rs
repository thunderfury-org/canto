use super::*;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct TestPortsWrapper {
    ports: PortsFilter,
}

#[test]
fn test_common_ports_match_openwrt_shellcrash() {
    assert_eq!(
        COMMON_PORTS,
        &[80, 143, 194, 443, 465, 587, 853, 993, 995, 5222, 8080, 8443]
    );
}

#[test]
fn test_should_apply_capture_modes() {
    let mut network = NetworkSettings::default();
    assert!(!network.enabled);
    assert!(!network.should_apply_capture(false).unwrap());
    assert!(!network.should_apply_capture(true).unwrap());

    network.enabled = true;
    assert!(network.should_apply_capture(false).unwrap());
    assert!(!network.should_apply_capture(true).unwrap());

    network.enabled = false;
    assert!(!network.should_apply_capture(false).unwrap());

    network.enabled = true;
    network.fwmark = network.routing_mark;
    let err = network.should_apply_capture(false).unwrap_err().to_string();
    assert!(err.contains("must be different"));

    network.fwmark = 424081;
    network.lan = false;
    network.local = false;
    network.docker = false;
    let err = network.should_apply_capture(false).unwrap_err().to_string();
    assert!(err.contains("network.lan"));

    network.lan = true;
    network.tcp = false;
    network.udp = false;
    let err = network.should_apply_capture(false).unwrap_err().to_string();
    assert!(err.contains("network.tcp"));
}

#[test]
fn test_validates_extended_network_fields() {
    let mut network = NetworkSettings {
        enabled: true,
        rule_priority: 1000,
        docker_cidrs: vec!["172.17.0.0/16".to_string()],
        lan_ipv6_cidrs: vec![
            "fe80::/10".to_string(),
            "2408:8266:e3a:13a0::/64".to_string(),
        ],
        bypass_marks: vec![
            MarkMatch {
                value: 0x80000,
                mask: Some(0xff0000),
            },
            MarkMatch {
                value: 42,
                mask: None,
            },
        ],
        dns_bypass_gids: vec![453],
        cn_ip_refresh_interval_secs: 604800,
        ..NetworkSettings::default()
    };
    network.validate().unwrap();

    network.rule_priority = 0;
    assert!(
        network
            .validate()
            .unwrap_err()
            .to_string()
            .contains("rule_priority")
    );
    network.rule_priority = 1;
    assert!(
        network
            .validate()
            .unwrap_err()
            .to_string()
            .contains("rule_priority")
    );
    network.rule_priority = 32766;
    assert!(
        network
            .validate()
            .unwrap_err()
            .to_string()
            .contains("rule_priority")
    );
    network.rule_priority = 1000;

    network.docker_cidrs = vec!["172.17.0.1".to_string()];
    assert!(
        network
            .validate()
            .unwrap_err()
            .to_string()
            .contains("docker_cidrs")
    );
    network.docker_cidrs = Vec::new();

    network.lan_ipv6_cidrs = vec!["192.168.5.0/24".to_string()];
    assert!(
        network
            .validate()
            .unwrap_err()
            .to_string()
            .contains("lan_ipv6_cidrs")
    );
    network.lan_ipv6_cidrs = Vec::new();

    network.bypass_marks = vec![MarkMatch {
        value: 0x80000,
        mask: Some(0),
    }];
    assert!(
        network
            .validate()
            .unwrap_err()
            .to_string()
            .contains("must not be zero")
    );
    network.bypass_marks = vec![MarkMatch {
        value: 0x80000,
        mask: Some(0xf000),
    }];
    assert!(
        network
            .validate()
            .unwrap_err()
            .to_string()
            .contains("outside mask")
    );
}

#[test]
fn test_parse_mark_match_formats_and_serde_roundtrip() {
    let masked = parse_mark_match("0x80000/0xff0000").unwrap();
    assert_eq!(masked.value, 0x80000);
    assert_eq!(masked.mask, Some(0xff0000));
    assert_eq!(masked.to_string(), "0x80000/0xff0000");

    let exact = parse_mark_match("256").unwrap();
    assert_eq!(exact.value, 256);
    assert_eq!(exact.mask, None);
    assert_eq!(exact.to_string(), "0x100");

    #[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
    struct MarksWrapper {
        bypass_marks: Vec<MarkMatch>,
    }
    let serialized = toml::to_string(&MarksWrapper {
        bypass_marks: vec![masked, exact],
    })
    .unwrap();
    let parsed: MarksWrapper = toml::from_str(&serialized).unwrap();
    assert_eq!(parsed.bypass_marks, vec![masked, exact]);

    assert!(toml::from_str::<MarksWrapper>(r#"bypass_marks = ["0x80000/0xf000"]"#).is_err());
    assert!(parse_mark_match("").is_err());
    assert!(parse_mark_match("not-a-mark").is_err());
    assert!(parse_mark_match("0x1/0x0").is_err());
    assert!(parse_mark_match("0x80000/0xf000").is_err());
    assert!(parse_mark_match("0x1/bad").is_err());
}

#[test]
fn test_rejects_removed_singbox_and_network_sections() {
    let both = r#"
[canto]
work_dir = "./run"

[singbox]
source = "./upstream.json"

[network]
enabled = true
"#;
    let err = Settings::from_toml_str(both).unwrap_err().to_string();
    assert!(err.contains("[singbox]"), "{err}");
    assert!(err.contains("[network]"), "{err}");
    assert!(err.contains("work_dir/gateway.json"), "{err}");

    let singbox_only = "[singbox]\nsource = \"./upstream.json\"\n";
    let err = Settings::from_toml_str(singbox_only)
        .unwrap_err()
        .to_string();
    assert!(err.contains("[singbox]"), "{err}");
    assert!(!err.contains("[network]"), "{err}");
    assert!(err.contains("work_dir/gateway.json"), "{err}");

    let network_only = "[network]\nenabled = true\n";
    let err = Settings::from_toml_str(network_only)
        .unwrap_err()
        .to_string();
    assert!(err.contains("[network]"), "{err}");
    assert!(err.contains("work_dir/gateway.json"), "{err}");

    let dir = std::env::temp_dir().join(format!("canto_settings_reject_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bad_path = dir.join("canto.toml");
    std::fs::write(&bad_path, network_only).unwrap();
    let err = Settings::from_file(&bad_path).unwrap_err().to_string();
    assert!(err.contains("work_dir/gateway.json"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_ignores_removed_legacy_keys_in_gateway_config() {
    let cfg: crate::config::GatewayConfig = serde_json::from_str(
        r#"{
  "enabled": true,
  "singbox": {
    "binary": "sing-box",
    "source": "./upstream.json",
    "config_path": "./run/config.json",
    "api_listen": "127.0.0.1:9090"
  },
  "network": {
    "enabled": true,
    "mode": "tun",
    "tproxy_port": 7893,
    "dns_port": 1053,
    "mixed_port": 7890,
    "fwmark": 424081,
    "routing_mark": 424080,
    "tun_interface": "tun0",
    "bypass_cn_ips": false,
    "bypass_reserved_ips": false,
    "lan_cidrs": ["192.168.100.0/24"]
  }
}"#,
    )
    .unwrap();

    assert!(cfg.enabled);
    assert_eq!(cfg.singbox.source, "./upstream.json");
    assert_eq!(cfg.singbox.refresh_interval_secs, 24 * 60 * 60);
    assert!(cfg.singbox.hosts_enabled);
    assert_eq!(cfg.singbox.hosts_paths, vec![PathBuf::from("/etc/hosts")]);
    assert_eq!(cfg.singbox.clash_api_listen, None);
    assert!(cfg.network.enabled);
    assert_eq!(cfg.network.tproxy_port, 7893);
    assert_eq!(cfg.network.lan_cidrs, vec!["192.168.100.0/24".to_string()]);
    assert_eq!(cfg.network.cn_ip_refresh_interval_secs, 604800);
    assert_eq!(cfg.network.rule_priority, 1000);
    assert!(cfg.network.lan);
    assert!(cfg.network.local);
    assert!(!cfg.network.docker);
    assert!(cfg.network.tcp);
    assert!(!cfg.network.udp);
    assert_eq!(cfg.network.ports, PortsFilter::Common);
    assert!(cfg.network.bypass_cn);
    assert!(cfg.network.should_apply_capture(false).unwrap());
}

#[test]
fn test_local_false_and_bypass_cn_are_valid() {
    let network = NetworkSettings {
        enabled: true,
        local: false,
        bypass_cn: true,
        ..NetworkSettings::default()
    };
    network.validate().unwrap();
    assert!(network.should_apply_capture(false).unwrap());
}

#[test]
fn test_parses_custom_scope_and_ports_config() {
    let cfg: crate::config::GatewayConfig = serde_json::from_str(
        r#"{
  "singbox": {
    "hosts_enabled": false,
    "hosts_paths": ["/etc/hosts", "/tmp/hosts/dhcp.cfg01411c"],
    "clash_api_listen": "0.0.0.0:9090"
  },
  "network": {
    "lan": true,
    "local": false,
    "docker": true,
    "docker_cidrs": ["172.17.0.0/16"],
    "lan_ipv6_cidrs": ["fe80::/10"],
    "bypass_marks": ["0x80000/0xff0000"],
    "dns_bypass_gids": [453],
    "cn_ip_refresh_interval_secs": 0,
    "rule_priority": 1200,
    "tcp": true,
    "udp": true,
    "ports": [80, 443, 8080]
  }
}"#,
    )
    .unwrap();
    assert!(!cfg.singbox.hosts_enabled);
    assert_eq!(cfg.singbox.hosts_paths.len(), 2);
    assert_eq!(
        cfg.singbox.clash_api_listen.as_deref(),
        Some("0.0.0.0:9090")
    );
    assert!(cfg.network.lan);
    assert!(!cfg.network.local);
    assert!(cfg.network.docker);
    assert_eq!(cfg.network.docker_cidrs, vec!["172.17.0.0/16"]);
    assert_eq!(cfg.network.lan_ipv6_cidrs, vec!["fe80::/10"]);
    assert_eq!(
        cfg.network.bypass_marks,
        vec![MarkMatch {
            value: 0x80000,
            mask: Some(0xff0000),
        }]
    );
    assert_eq!(cfg.network.dns_bypass_gids, vec![453]);
    assert_eq!(cfg.network.cn_ip_refresh_interval_secs, 0);
    assert_eq!(cfg.network.rule_priority, 1200);
    assert!(cfg.network.tcp);
    assert!(cfg.network.udp);
    assert_eq!(cfg.network.ports, PortsFilter::Custom(vec![80, 443, 8080]));
    assert_eq!(cfg.network.ports.ports(), Some(vec![80, 443, 8080]));
}

#[test]
fn test_ports_filter_serialization_roundtrip() {
    let common = TestPortsWrapper {
        ports: PortsFilter::Common,
    };
    let toml_common = toml::to_string(&common).unwrap();
    assert!(toml_common.contains(r#"ports = "common""#));
    let parsed_common: TestPortsWrapper = toml::from_str(&toml_common).unwrap();
    assert_eq!(parsed_common.ports, PortsFilter::Common);

    let all = TestPortsWrapper {
        ports: PortsFilter::All,
    };
    let toml_all = toml::to_string(&all).unwrap();
    assert!(toml_all.contains(r#"ports = "all""#));
    let parsed_all: TestPortsWrapper = toml::from_str(&toml_all).unwrap();
    assert_eq!(parsed_all.ports, PortsFilter::All);

    let custom = TestPortsWrapper {
        ports: PortsFilter::Custom(vec![80, 443]),
    };
    let toml_custom = toml::to_string(&custom).unwrap();
    let parsed_custom: TestPortsWrapper = toml::from_str(&toml_custom).unwrap();
    assert_eq!(parsed_custom.ports, PortsFilter::Custom(vec![80, 443]));
}

#[test]
fn test_ports_filter_rejects_invalid_values() {
    let err = toml::from_str::<TestPortsWrapper>(r#"ports = "invalid""#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("invalid ports filter"));

    let err = toml::from_str::<TestPortsWrapper>("ports = []")
        .unwrap_err()
        .to_string();
    assert!(err.contains("ports list must not be empty"));

    let err = toml::from_str::<TestPortsWrapper>("ports = [0, 80]")
        .unwrap_err()
        .to_string();
    assert!(err.contains("port number 0 is invalid"));
}

#[test]
fn test_parses_url_source_and_refresh_interval() {
    let cfg: crate::config::GatewayConfig = serde_json::from_str(
        r#"{
  "singbox": {
    "source": "https://config.example/source.json",
    "refresh_interval_secs": 3600
  }
}"#,
    )
    .unwrap();
    assert_eq!(cfg.singbox.source, "https://config.example/source.json");
    assert_eq!(cfg.singbox.refresh_interval_secs, 3600);
}

#[test]
fn test_parses_web_settings_defaults_validation_and_custom() {
    let default_settings = Settings::from_toml_str("").unwrap();
    assert!(!default_settings.web.enabled);
    assert!(default_settings.web.studio);
    assert!(!default_settings.web.gateway);
    assert!(!default_settings.web.wan_access);
    assert!(!default_settings.web.admin_token_from_env);
    assert_eq!(default_settings.web.listen, "0.0.0.0:5800");
    assert_eq!(default_settings.web.admin_token, "");
    assert_eq!(default_settings.web.public_url, None);
    assert_eq!(default_settings.web.source_refresh_ttl_secs, 3600);
    assert_eq!(
        default_settings.web.resolve_public_url(),
        "http://0.0.0.0:5800"
    );
    default_settings.web.validate().unwrap();

    let custom_toml = r#"
[web]
enabled = true
studio = false
gateway = true
wan_access = true
listen = "127.0.0.1:9000"
admin_token = "my-secret-token"
public_url = "https://canto.example.com/"
source_refresh_ttl_secs = 900
"#;
    let custom_settings = Settings::from_toml_str(custom_toml).unwrap();
    custom_settings.web.validate().unwrap();
    assert!(custom_settings.web.enabled);
    assert!(!custom_settings.web.studio);
    assert!(custom_settings.web.gateway);
    assert!(custom_settings.web.wan_access);
    assert_eq!(custom_settings.web.listen, "127.0.0.1:9000");
    assert_eq!(custom_settings.web.admin_token, "my-secret-token");
    assert_eq!(custom_settings.web.source_refresh_ttl_secs, 900);
    assert_eq!(
        custom_settings.web.public_url,
        Some("https://canto.example.com/".to_string())
    );
    assert_eq!(
        custom_settings.web.resolve_public_url(),
        "https://canto.example.com"
    );

    let invalid_web = WebSettings {
        enabled: true,
        studio: false,
        gateway: false,
        ..WebSettings::default()
    };
    let err = invalid_web.validate().unwrap_err().to_string();
    assert!(err.contains("studio") && err.contains("gateway"), "{err}");

    let invalid_port = WebSettings {
        enabled: true,
        studio: true,
        listen: "127.0.0.1:0".to_string(),
        ..WebSettings::default()
    };
    assert!(invalid_port.validate().is_err());

    let roundtrip_str = custom_settings.to_toml_string().unwrap();
    let parsed_roundtrip = Settings::from_toml_str(&roundtrip_str).unwrap();
    assert_eq!(parsed_roundtrip.web, custom_settings.web);

    let example = Settings::from_file(std::path::Path::new("canto.example.toml")).unwrap();
    assert!(!example.web.enabled);
    assert!(example.web.studio);
    assert!(!example.web.gateway);
    assert!(!example.web.wan_access);
    assert_eq!(example.web.listen, "0.0.0.0:5800");

    let docker_cfg = Settings::from_file(std::path::Path::new("docker/canto.toml")).unwrap();
    assert!(docker_cfg.web.enabled);
    assert!(docker_cfg.web.studio);
    assert!(!docker_cfg.web.gateway);
}

#[test]
fn test_openwrt_bootstrap_example_parses() {
    let openwrt_cfg =
        Settings::from_file(std::path::Path::new("deploy/openwrt/canto.toml.example")).unwrap();
    assert!(openwrt_cfg.web.enabled);
    assert!(!openwrt_cfg.web.studio);
    assert!(openwrt_cfg.web.gateway);
    assert!(!openwrt_cfg.web.wan_access);
}

#[test]
fn test_cn_ip_urls_default_and_validation() {
    let default_cfg = crate::config::GatewayConfig::default();
    assert!(default_cfg.network.cn_ip_urls.is_empty());

    let configured: crate::config::GatewayConfig = serde_json::from_str(
        r#"{
  "network": {
    "enabled": true,
    "cn_ip_urls": [
      "https://mirror-a.example/cn_ip.txt",
      "http://mirror-b.example:8080/list.txt",
      "https://mirror-a.example/cn_ip.txt"
    ]
  }
}"#,
    )
    .unwrap();
    configured.network.validate().unwrap();
    assert_eq!(
        crate::network::cnip::resolve_cn_ip_urls(&configured.network.cn_ip_urls).unwrap(),
        vec![
            "https://mirror-a.example/cn_ip.txt".to_string(),
            "http://mirror-b.example:8080/list.txt".to_string(),
        ]
    );

    for bad in [
        "",
        "   ",
        "/etc/canto/cn_ip.txt",
        "./cn_ip.txt",
        "ftp://example.com/cn_ip.txt",
        "file:///etc/canto/cn_ip.txt",
        "https://",
        "https://example.com/has space.txt",
    ] {
        let network = NetworkSettings {
            cn_ip_urls: vec![bad.to_string()],
            ..NetworkSettings::default()
        };
        assert!(
            network.validate().is_err(),
            "expected cn_ip_urls entry {bad:?} to fail validation"
        );
    }
}

#[test]
fn test_env_overrides_bootstrap_settings_only() {
    let mut settings = Settings::default();
    settings
        .apply_env_overrides_with(|key| match key {
            "CANTO_WORK_DIR" => Some("/data".to_string()),
            "CANTO_WEB_ENABLED" => Some("1".to_string()),
            "CANTO_WEB_STUDIO" => Some("false".to_string()),
            "CANTO_WEB_GATEWAY" => Some("yes".to_string()),
            "CANTO_WEB_WAN_ACCESS" => Some("on".to_string()),
            "CANTO_WEB_LISTEN" => Some("0.0.0.0:8080".to_string()),
            "CANTO_ADMIN_TOKEN" => Some("env-secret".to_string()),
            "CANTO_PUBLIC_URL" => Some("https://studio.example.com".to_string()),
            "CANTO_WEB_SOURCE_REFRESH_TTL_SECS" => Some("1800".to_string()),
            // Removed gateway env vars must be ignored without error
            "CANTO_NETWORK_ENABLED" => Some("maybe".to_string()),
            "CANTO_SINGBOX_REFRESH_INTERVAL_SECS" => Some("abc".to_string()),
            "CANTO_SINGBOX_BINARY" => Some("/ignored".to_string()),
            _ => None,
        })
        .unwrap();

    assert_eq!(settings.canto.work_dir, PathBuf::from("/data"));
    assert!(settings.web.enabled);
    assert!(!settings.web.studio);
    assert!(settings.web.gateway);
    assert!(settings.web.wan_access);
    assert_eq!(settings.web.listen, "0.0.0.0:8080");
    assert_eq!(settings.web.admin_token, "env-secret");
    assert!(settings.web.admin_token_from_env);
    assert_eq!(
        settings.web.public_url,
        Some("https://studio.example.com".to_string())
    );
    assert_eq!(settings.web.source_refresh_ttl_secs, 1800);
}

#[test]
fn test_env_overrides_ignore_empty_and_reject_invalid() {
    let mut settings = Settings::default();
    settings.web.admin_token = "keep-me".to_string();
    settings
        .apply_env_overrides_with(|key| match key {
            "CANTO_ADMIN_TOKEN" => Some("   ".to_string()),
            _ => None,
        })
        .unwrap();
    assert_eq!(settings.web.admin_token, "keep-me");
    assert!(!settings.web.admin_token_from_env);

    for bad_bool_key in [
        "CANTO_WEB_ENABLED",
        "CANTO_WEB_STUDIO",
        "CANTO_WEB_GATEWAY",
        "CANTO_WEB_WAN_ACCESS",
    ] {
        let err = settings
            .apply_env_overrides_with(|key| (key == bad_bool_key).then(|| "maybe".to_string()))
            .unwrap_err()
            .to_string();
        assert!(err.contains(bad_bool_key), "{err}");
    }

    let err = settings
        .apply_env_overrides_with(|key| match key {
            "CANTO_WEB_SOURCE_REFRESH_TTL_SECS" => Some("nope".to_string()),
            _ => None,
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("CANTO_WEB_SOURCE_REFRESH_TTL_SECS"));
}

#[test]
fn test_singbox_update_settings_defaults_and_validation() {
    let default_cfg = crate::config::GatewayConfig::default();
    assert_eq!(default_cfg.singbox.update.version, "1.14");
    assert!(!default_cfg.singbox.update.auto_download);
    assert!(!default_cfg.singbox.update.keep_backup);
    assert!(default_cfg.singbox.update.target.is_none());
    assert!(default_cfg.singbox.update.download_mirrors.is_empty());
    assert!(default_cfg.singbox.update.api_base_url.is_none());
    default_cfg.singbox.update.validate().unwrap();

    let configured: crate::config::GatewayConfig = serde_json::from_str(
        r#"{
  "singbox": {
    "binary": "/usr/bin/sing-box",
    "source": "https://example.com/sub.json",
    "update": {
      "version": "1.14.9",
      "auto_download": true,
      "keep_backup": true,
      "target": "linux-amd64-musl",
      "api_base_url": "https://api-proxy.example.com",
      "download_mirrors": ["https://mirror-a.example.com", "http://mirror-b.example.com:8080"]
    }
  }
}"#,
    )
    .unwrap();
    configured.singbox.update.validate().unwrap();
    assert_eq!(configured.singbox.update.version, "1.14.9");
    assert!(configured.singbox.update.auto_download);
    assert!(configured.singbox.update.keep_backup);

    for bad_version in ["", "1.13", "1.13.9", "1.14.0-beta.1", "invalid", "1.14/x"] {
        let cfg = SingBoxUpdateSettings {
            version: bad_version.to_string(),
            ..SingBoxUpdateSettings::default()
        };
        assert!(
            cfg.validate().is_err(),
            "expected version {bad_version:?} to fail validation"
        );
    }

    for bad_url in [
        "",
        "   ",
        "ftp://mirror.example.com",
        "file:///tmp/mirror",
        "https://",
        "https://mirror.example.com?token=1",
        "https://mirror.example.com#frag",
        "https://mirror.example.com/has space",
    ] {
        let api_cfg = SingBoxUpdateSettings {
            api_base_url: Some(bad_url.to_string()),
            ..SingBoxUpdateSettings::default()
        };
        assert!(
            api_cfg.validate().is_err(),
            "expected api_base_url {bad_url:?} to fail validation"
        );

        let mirror_cfg = SingBoxUpdateSettings {
            download_mirrors: vec![bad_url.to_string()],
            ..SingBoxUpdateSettings::default()
        };
        assert!(
            mirror_cfg.validate().is_err(),
            "expected download_mirrors entry {bad_url:?} to fail validation"
        );
    }

    for bad_target in ["", "../linux-amd64", "linux/amd64", "linux amd64"] {
        let cfg = SingBoxUpdateSettings {
            target: Some(bad_target.to_string()),
            ..SingBoxUpdateSettings::default()
        };
        assert!(
            cfg.validate().is_err(),
            "expected target {bad_target:?} to fail validation"
        );
    }
}

#[test]
fn test_ipv6_policy_and_ipv6_network_fields_defaults_serde_and_validation() {
    let default_cfg = crate::config::GatewayConfig::default();
    assert_eq!(default_cfg.network.ipv6, Ipv6Policy::Passthrough);
    assert!(default_cfg.network.cn_ipv6_urls.is_empty());
    assert!(default_cfg.network.docker_ipv6_cidrs.is_empty());

    // Backward compatibility: omitting new fields deserializes to defaults.
    let minimal: crate::config::GatewayConfig =
        serde_json::from_str(r#"{"network": {"enabled": true}}"#).unwrap();
    assert_eq!(minimal.network.ipv6, Ipv6Policy::Passthrough);
    assert!(minimal.network.cn_ipv6_urls.is_empty());
    assert!(minimal.network.docker_ipv6_cidrs.is_empty());

    // Roundtrip all Ipv6Policy variants and valid IPv6 fields.
    for (raw, expected) in [
        ("passthrough", Ipv6Policy::Passthrough),
        ("tproxy", Ipv6Policy::Tproxy),
        ("block", Ipv6Policy::Block),
    ] {
        let parsed: crate::config::GatewayConfig = serde_json::from_str(&format!(
            r#"{{
  "network": {{
    "enabled": true,
    "ipv6": "{raw}",
    "cn_ipv6_urls": [
      "https://mirror-a.example/cn_ipv6.txt",
      "https://mirror-a.example/cn_ipv6.txt",
      "http://mirror-b.example:8080/cn_ipv6.txt"
    ],
    "docker_ipv6_cidrs": ["fd00:dead:beef::/48", "2001:db8:d0c::/64"]
  }}
}}"#
        ))
        .unwrap();
        assert_eq!(parsed.network.ipv6, expected);
        assert_eq!(parsed.network.ipv6.as_str(), raw);
        parsed.network.validate().unwrap();
        let serialized = serde_json::to_string(&parsed).unwrap();
        assert!(serialized.contains(&format!(r#""ipv6":"{raw}""#)));
    }

    assert!(
        serde_json::from_str::<crate::config::GatewayConfig>(r#"{"network": {"ipv6": "invalid"}}"#)
            .is_err()
    );

    // Invalid docker_ipv6_cidrs
    let bad_docker_v6 = NetworkSettings {
        docker_ipv6_cidrs: vec!["172.17.0.0/16".to_string()],
        ..NetworkSettings::default()
    };
    let err = bad_docker_v6.validate().unwrap_err().to_string();
    assert!(err.contains("docker_ipv6_cidrs"), "{err}");

    // Invalid cn_ipv6_urls
    for bad in [
        "",
        "   ",
        "/etc/canto/cn_ipv6.txt",
        "ftp://example.com/cn_ipv6.txt",
        "https://",
        "https://example.com/has space.txt",
    ] {
        let network = NetworkSettings {
            cn_ipv6_urls: vec![bad.to_string()],
            ..NetworkSettings::default()
        };
        let err = network.validate().unwrap_err().to_string();
        assert!(
            err.contains("cn_ipv6_urls"),
            "expected cn_ipv6_urls error for {bad:?}, got: {err}"
        );
    }
}
