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
fn test_ignores_removed_legacy_toml_keys() {
    let settings: Settings = toml::from_str(
        r#"
[canto]
work_dir = "./run"
log_level = "debug"

[singbox]
binary = "sing-box"
source = "./upstream.json"
config_path = "./run/config.json"
api_listen = "127.0.0.1:9090"

[network]
enabled = true
mode = "tun"
tproxy_port = 7893
dns_port = 1053
mixed_port = 7890
fwmark = 424081
routing_mark = 424080
tun_interface = "tun0"
bypass_cn_ips = false
bypass_reserved_ips = false
lan_cidrs = ["192.168.100.0/24"]
"#,
    )
    .unwrap();

    assert_eq!(settings.canto.work_dir, PathBuf::from("./run"));
    assert_eq!(settings.singbox.source, "./upstream.json");
    assert_eq!(settings.singbox.refresh_interval_secs, 24 * 60 * 60);
    assert!(settings.singbox.hosts_enabled);
    assert_eq!(
        settings.singbox.hosts_paths,
        vec![PathBuf::from("/etc/hosts")]
    );
    assert_eq!(settings.singbox.clash_api_listen, None);
    assert!(settings.network.enabled);
    assert_eq!(settings.network.tproxy_port, 7893);
    assert_eq!(
        settings.network.lan_cidrs,
        vec!["192.168.100.0/24".to_string()]
    );
    assert_eq!(settings.network.cn_ip_refresh_interval_secs, 604800);
    assert_eq!(settings.network.rule_priority, 1000);
    assert!(settings.network.lan);
    assert!(settings.network.local);
    assert!(!settings.network.docker);
    assert!(settings.network.tcp);
    assert!(!settings.network.udp);
    assert_eq!(settings.network.ports, PortsFilter::Common);
    assert!(settings.network.bypass_cn);
    assert!(settings.network.should_apply_capture(false).unwrap());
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
    let settings: Settings = toml::from_str(
        r#"
[singbox]
hosts_enabled = false
hosts_paths = ["/etc/hosts", "/tmp/hosts/dhcp.cfg01411c"]
clash_api_listen = "0.0.0.0:9090"

[network]
lan = true
local = false
docker = true
docker_cidrs = ["172.17.0.0/16"]
lan_ipv6_cidrs = ["fe80::/10"]
bypass_marks = ["0x80000/0xff0000"]
dns_bypass_gids = [453]
cn_ip_refresh_interval_secs = 0
rule_priority = 1200
tcp = true
udp = true
ports = [80, 443, 8080]
"#,
    )
    .unwrap();
    assert!(!settings.singbox.hosts_enabled);
    assert_eq!(settings.singbox.hosts_paths.len(), 2);
    assert_eq!(
        settings.singbox.clash_api_listen.as_deref(),
        Some("0.0.0.0:9090")
    );
    assert!(settings.network.lan);
    assert!(!settings.network.local);
    assert!(settings.network.docker);
    assert_eq!(settings.network.docker_cidrs, vec!["172.17.0.0/16"]);
    assert_eq!(settings.network.lan_ipv6_cidrs, vec!["fe80::/10"]);
    assert_eq!(
        settings.network.bypass_marks,
        vec![MarkMatch {
            value: 0x80000,
            mask: Some(0xff0000),
        }]
    );
    assert_eq!(settings.network.dns_bypass_gids, vec![453]);
    assert_eq!(settings.network.cn_ip_refresh_interval_secs, 0);
    assert_eq!(settings.network.rule_priority, 1200);
    assert!(settings.network.tcp);
    assert!(settings.network.udp);
    assert_eq!(
        settings.network.ports,
        PortsFilter::Custom(vec![80, 443, 8080])
    );
    assert_eq!(settings.network.ports.ports(), Some(vec![80, 443, 8080]));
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
    let settings: Settings = toml::from_str(
        r#"
[singbox]
source = "https://config.example/source.json"
refresh_interval_secs = 3600
"#,
    )
    .unwrap();
    assert_eq!(
        settings.singbox.source,
        "https://config.example/source.json"
    );
    assert_eq!(settings.singbox.refresh_interval_secs, 3600);
}

#[test]
fn test_parses_web_settings_defaults_and_custom() {
    let default_settings: Settings = toml::from_str("").unwrap();
    assert!(!default_settings.web.enabled);
    assert_eq!(default_settings.web.listen, "0.0.0.0:5800");
    assert_eq!(default_settings.web.admin_token, "");
    assert_eq!(default_settings.web.public_url, None);
    assert_eq!(default_settings.web.source_refresh_ttl_secs, 3600);
    assert_eq!(
        default_settings.web.resolve_public_url(),
        "http://0.0.0.0:5800"
    );

    let custom_toml = r#"
[web]
enabled = true
listen = "127.0.0.1:9000"
admin_token = "my-secret-token"
public_url = "https://canto.example.com/"
source_refresh_ttl_secs = 900
"#;
    let custom_settings: Settings = toml::from_str(custom_toml).unwrap();
    assert!(custom_settings.web.enabled);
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

    let roundtrip_str = custom_settings.to_toml_string().unwrap();
    let parsed_roundtrip: Settings = toml::from_str(&roundtrip_str).unwrap();
    assert_eq!(parsed_roundtrip.web, custom_settings.web);

    let example = Settings::from_file(std::path::Path::new("canto.example.toml")).unwrap();
    assert!(!example.web.enabled);
    assert_eq!(example.web.listen, "0.0.0.0:5800");
    assert_eq!(example.web.admin_token, "secret_admin_tok_canto_2026");
    assert!(example.network.cn_ip_urls.is_empty());
}

#[test]
fn test_cn_ip_urls_default_validation_and_no_env_override() {
    let default_settings: Settings = toml::from_str("").unwrap();
    assert!(default_settings.network.cn_ip_urls.is_empty());

    let configured: Settings = toml::from_str(
        r#"
[network]
enabled = true
cn_ip_urls = [
  "https://mirror-a.example/cn_ip.txt",
  "http://mirror-b.example:8080/list.txt",
  "https://mirror-a.example/cn_ip.txt",
]
"#,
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

    let mut env_settings = Settings::default();
    env_settings.network.cn_ip_refresh_interval_secs = 604800;
    env_settings.network.cn_ip_urls = vec!["https://keep.example/cn.txt".to_string()];
    env_settings
        .apply_env_overrides_with(|key| match key {
            "CANTO_NETWORK_CN_IP_URLS" => Some("https://ignored.example/cn.txt".to_string()),
            "CANTO_NETWORK_CN_IP_REFRESH_INTERVAL_SECS" => Some("60".to_string()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        env_settings.network.cn_ip_urls,
        vec!["https://keep.example/cn.txt".to_string()]
    );
    assert_eq!(env_settings.network.cn_ip_refresh_interval_secs, 604800);
}

#[test]
fn test_omitted_network_enabled_defaults_to_false() {
    let settings: Settings = toml::from_str(
        r#"
[web]
enabled = true
admin_token = "tok"
"#,
    )
    .unwrap();
    assert!(!settings.network.enabled);
    assert!(settings.web.enabled);
}

#[test]
fn test_env_overrides_settings() {
    let mut settings = Settings::default();
    settings
        .apply_env_overrides_with(|key| match key {
            "CANTO_WORK_DIR" => Some("/data".to_string()),
            "CANTO_SINGBOX_BINARY" => Some("/usr/local/bin/sing-box".to_string()),
            "CANTO_SINGBOX_SOURCE" => Some("https://example.com/sub.json".to_string()),
            "CANTO_SINGBOX_CONFIG_PATH" => Some("/data/config.json".to_string()),
            "CANTO_SINGBOX_REFRESH_INTERVAL_SECS" => Some("3600".to_string()),
            "CANTO_SINGBOX_CLASH_API_LISTEN" => Some("0.0.0.0:9090".to_string()),
            "CANTO_NETWORK_ENABLED" => Some("true".to_string()),
            "CANTO_WEB_ENABLED" => Some("1".to_string()),
            "CANTO_WEB_LISTEN" => Some("0.0.0.0:8080".to_string()),
            "CANTO_ADMIN_TOKEN" => Some("env-secret".to_string()),
            "CANTO_PUBLIC_URL" => Some("https://studio.example.com".to_string()),
            "CANTO_WEB_SOURCE_REFRESH_TTL_SECS" => Some("1800".to_string()),
            _ => None,
        })
        .unwrap();

    assert_eq!(settings.canto.work_dir, PathBuf::from("/data"));
    assert_eq!(
        settings.singbox.binary,
        PathBuf::from("/usr/local/bin/sing-box")
    );
    assert_eq!(settings.singbox.source, "https://example.com/sub.json");
    assert_eq!(
        settings.singbox.config_path,
        PathBuf::from("/data/config.json")
    );
    assert_eq!(settings.singbox.refresh_interval_secs, 3600);
    assert_eq!(
        settings.singbox.clash_api_listen.as_deref(),
        Some("0.0.0.0:9090")
    );
    assert!(settings.network.enabled);
    assert!(settings.web.enabled);
    assert_eq!(settings.web.listen, "0.0.0.0:8080");
    assert_eq!(settings.web.admin_token, "env-secret");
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

    let err = settings
        .apply_env_overrides_with(|key| match key {
            "CANTO_NETWORK_ENABLED" => Some("maybe".to_string()),
            _ => None,
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("CANTO_NETWORK_ENABLED"));

    let err = settings
        .apply_env_overrides_with(|key| match key {
            "CANTO_SINGBOX_REFRESH_INTERVAL_SECS" => Some("abc".to_string()),
            _ => None,
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("CANTO_SINGBOX_REFRESH_INTERVAL_SECS"));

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
fn test_singbox_update_settings_defaults_validation_and_no_env_override() {
    let default_settings: Settings = toml::from_str("").unwrap();
    assert_eq!(default_settings.singbox.update.version, "1.14");
    assert!(!default_settings.singbox.update.auto_download);
    assert!(!default_settings.singbox.update.keep_backup);
    assert!(default_settings.singbox.update.target.is_none());
    assert!(default_settings.singbox.update.download_mirrors.is_empty());
    assert!(default_settings.singbox.update.api_base_url.is_none());
    default_settings.singbox.update.validate().unwrap();

    let configured: Settings = toml::from_str(
        r#"
[singbox]
binary = "/usr/bin/sing-box"
source = "https://example.com/sub.json"

[singbox.update]
version = "1.14.9"
auto_download = true
keep_backup = true
target = "linux-amd64-musl"
api_base_url = "https://api-proxy.example.com"
download_mirrors = ["https://mirror-a.example.com", "http://mirror-b.example.com:8080"]
"#,
    )
    .unwrap();
    configured.singbox.update.validate().unwrap();
    assert_eq!(configured.singbox.update.version, "1.14.9");
    assert!(configured.singbox.update.auto_download);
    assert!(configured.singbox.update.keep_backup);

    // Invalid version specs (including < 1.14.0 and 1.14.0-beta.1).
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

    // Invalid URLs for api_base_url and download_mirrors.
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

    // Invalid target overrides.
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

    // No CANTO_SINGBOX_UPDATE_* environment overrides in phase 1.
    let mut env_settings = Settings::default();
    env_settings
        .apply_env_overrides_with(|key| match key {
            "CANTO_SINGBOX_UPDATE_VERSION" => Some("latest".to_string()),
            "CANTO_SINGBOX_UPDATE_AUTO_DOWNLOAD" => Some("true".to_string()),
            "CANTO_SINGBOX_UPDATE_KEEP_BACKUP" => Some("true".to_string()),
            "CANTO_SINGBOX_UPDATE_TARGET" => Some("linux-arm64".to_string()),
            "CANTO_SINGBOX_UPDATE_API_BASE_URL" => Some("https://evil.example".to_string()),
            "CANTO_SINGBOX_UPDATE_DOWNLOAD_MIRRORS" => Some("https://evil.example".to_string()),
            _ => None,
        })
        .unwrap();
    assert_eq!(env_settings.singbox.update.version, "1.14");
    assert!(!env_settings.singbox.update.auto_download);
    assert!(!env_settings.singbox.update.keep_backup);
    assert!(env_settings.singbox.update.target.is_none());
    assert!(env_settings.singbox.update.api_base_url.is_none());
    assert!(env_settings.singbox.update.download_mirrors.is_empty());
}
