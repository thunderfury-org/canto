use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fs;
use std::path::{Path, PathBuf};
use tracing::info;

use crate::error::{CantoError, Result};

pub const COMMON_PORTS: &[u16] = &[80, 143, 194, 443, 465, 587, 853, 993, 995, 5222, 8080, 8443];

/// Parsed `meta mark` matcher (`<value>` or `<value>/<mask>`) for output bypass rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkMatch {
    pub value: u32,
    pub mask: Option<u32>,
}

impl std::fmt::Display for MarkMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.mask {
            Some(mask) => write!(f, "{:#x}/{mask:#x}", self.value),
            None => write!(f, "{:#x}", self.value),
        }
    }
}

impl Serialize for MarkMatch {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for MarkMatch {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        parse_mark_match(&raw).map_err(de::Error::custom)
    }
}

pub fn parse_mark_match(raw: &str) -> Result<MarkMatch> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CantoError::Config(
            "network.bypass_marks entry must not be empty".to_string(),
        ));
    }
    let (value_raw, mask_raw) = match trimmed.split_once('/') {
        Some((v, m)) => (v.trim(), Some(m.trim())),
        None => (trimmed, None),
    };
    let value = parse_u32_mark(value_raw).map_err(|_| {
        CantoError::Config(format!(
            "invalid mark value '{value_raw}' in network.bypass_marks: {trimmed}"
        ))
    })?;
    let mask = match mask_raw {
        Some(m) => {
            let parsed = parse_u32_mark(m).map_err(|_| {
                CantoError::Config(format!(
                    "invalid mark mask '{m}' in network.bypass_marks: {trimmed}"
                ))
            })?;
            if parsed == 0 {
                return Err(CantoError::Config(format!(
                    "mark mask must not be zero in network.bypass_marks: {trimmed}"
                )));
            }
            if (value & !parsed) != 0 {
                return Err(CantoError::Config(format!(
                    "mark value '{value_raw}' has bits outside mask '{m}' in network.bypass_marks: {trimmed}"
                )));
            }
            Some(parsed)
        }
        None => None,
    };
    Ok(MarkMatch { value, mask })
}

pub fn parse_u32_mark(raw: &str) -> std::result::Result<u32, std::num::ParseIntError> {
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16)
    } else {
        raw.parse::<u32>()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PortsFilter {
    #[default]
    Common,
    All,
    Custom(Vec<u16>),
}

impl PortsFilter {
    pub fn ports(&self) -> Option<Vec<u16>> {
        match self {
            Self::Common => Some(COMMON_PORTS.to_vec()),
            Self::All => None,
            Self::Custom(ports) => Some(ports.clone()),
        }
    }
}

impl Serialize for PortsFilter {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Common => serializer.serialize_str("common"),
            Self::All => serializer.serialize_str("all"),
            Self::Custom(ports) => ports.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for PortsFilter {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct PortsFilterVisitor;

        impl<'de> Visitor<'de> for PortsFilterVisitor {
            type Value = PortsFilter;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str(r#""common", "all", or a list of port numbers (1-65535)"#)
            }

            fn visit_str<E>(self, value: &str) -> std::result::Result<PortsFilter, E>
            where
                E: de::Error,
            {
                match value.to_ascii_lowercase().as_str() {
                    "common" => Ok(PortsFilter::Common),
                    "all" => Ok(PortsFilter::All),
                    other => Err(de::Error::custom(format!(
                        "invalid ports filter '{other}'; expected 'common', 'all', or an array of ports"
                    ))),
                }
            }

            fn visit_seq<A>(self, mut seq: A) -> std::result::Result<PortsFilter, A::Error>
            where
                A: de::SeqAccess<'de>,
            {
                let mut ports = Vec::new();
                while let Some(port) = seq.next_element::<u16>()? {
                    if port == 0 {
                        return Err(de::Error::custom("port number 0 is invalid"));
                    }
                    if !ports.contains(&port) {
                        ports.push(port);
                    }
                }
                if ports.is_empty() {
                    return Err(de::Error::custom("ports list must not be empty"));
                }
                ports.sort_unstable();
                Ok(PortsFilter::Custom(ports))
            }
        }

        deserializer.deserialize_any(PortsFilterVisitor)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Settings {
    pub canto: CantoSettings,
    pub web: WebSettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebSettings {
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub studio: bool,
    #[serde(default)]
    pub gateway: bool,
    #[serde(default)]
    pub wan_access: bool,
    pub listen: String,
    pub admin_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    #[serde(default = "default_source_refresh_ttl_secs")]
    pub source_refresh_ttl_secs: u64,
    #[serde(skip)]
    pub admin_token_from_env: bool,
}

impl Default for WebSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            studio: true,
            gateway: false,
            wan_access: false,
            listen: "0.0.0.0:5800".to_string(),
            admin_token: String::new(),
            public_url: None,
            source_refresh_ttl_secs: default_source_refresh_ttl_secs(),
            admin_token_from_env: false,
        }
    }
}

fn default_source_refresh_ttl_secs() -> u64 {
    3600
}

impl WebSettings {
    pub fn validate(&self) -> Result<()> {
        if self.enabled {
            if !self.studio && !self.gateway {
                return Err(CantoError::Config(
                    "when [web].enabled is true, at least one of [web].studio or [web].gateway must be true".to_string(),
                ));
            }
            crate::config::overlay::parse_listen_port(&self.listen)?;
        }
        Ok(())
    }

    pub fn resolve_public_url(&self) -> String {
        if let Some(ref url) = self.public_url {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                return trimmed.trim_end_matches('/').to_string();
            }
        }
        format!("http://{}", self.listen)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CantoSettings {
    pub work_dir: PathBuf,
}

impl Default for CantoSettings {
    fn default() -> Self {
        Self {
            work_dir: PathBuf::from("./run"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SingBoxUpdateSettings {
    #[serde(default = "default_singbox_update_version")]
    pub version: String,
    #[serde(default)]
    pub auto_download: bool,
    #[serde(default)]
    pub keep_backup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default)]
    pub download_mirrors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_base_url: Option<String>,
}

impl Default for SingBoxUpdateSettings {
    fn default() -> Self {
        Self {
            version: default_singbox_update_version(),
            auto_download: false,
            keep_backup: false,
            target: None,
            download_mirrors: Vec::new(),
            api_base_url: None,
        }
    }
}

fn default_singbox_update_version() -> String {
    "1.14".to_string()
}

impl SingBoxUpdateSettings {
    pub fn validate(&self) -> Result<()> {
        crate::singbox::VersionSpec::parse(&self.version)?;
        if let Some(ref target) = self.target {
            crate::singbox::validate_target_override(target)?;
        }
        if let Some(ref api_base) = self.api_base_url {
            validate_http_base_url(api_base, "singbox.update.api_base_url")?;
        }
        for mirror in &self.download_mirrors {
            validate_http_base_url(mirror, "singbox.update.download_mirrors")?;
        }
        Ok(())
    }
}

fn validate_http_base_url(raw: &str, field: &str) -> Result<String> {
    let validated = validate_http_url(raw, field, false)?;
    Ok(validated.trim_end_matches('/').to_string())
}

pub(crate) fn validate_http_url(
    raw: &str,
    field: &str,
    allow_query_or_fragment: bool,
) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CantoError::Config(format!("{field} must not be empty")));
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(CantoError::Config(format!(
            "invalid URL in {field} (contains whitespace): '{trimmed}'"
        )));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| CantoError::Config(format!("invalid URL in {field} '{trimmed}': {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(CantoError::Config(format!(
            "{field} must use http:// or https:// with a host: '{trimmed}'"
        )));
    }
    if !allow_query_or_fragment && (parsed.query().is_some() || parsed.fragment().is_some()) {
        return Err(CantoError::Config(format!(
            "{field} must not include query parameters or fragments: '{trimmed}'"
        )));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SingBoxSettings {
    pub binary: PathBuf,
    pub source: String,
    pub config_path: PathBuf,
    #[serde(default = "default_refresh_interval_secs")]
    pub refresh_interval_secs: u64,
    #[serde(default = "default_true")]
    pub hosts_enabled: bool,
    #[serde(default = "default_hosts_paths")]
    pub hosts_paths: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_api_listen: Option<String>,
    #[serde(default)]
    pub update: SingBoxUpdateSettings,
}

impl Default for SingBoxSettings {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("sing-box"),
            source: String::from(".data/config-with-tailscale.json"),
            config_path: PathBuf::from("./run/config.json"),
            refresh_interval_secs: default_refresh_interval_secs(),
            hosts_enabled: true,
            hosts_paths: default_hosts_paths(),
            clash_api_listen: None,
            update: SingBoxUpdateSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ipv6Policy {
    #[default]
    Passthrough,
    Tproxy,
    Block,
}

impl Ipv6Policy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passthrough => "passthrough",
            Self::Tproxy => "tproxy",
            Self::Block => "block",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkSettings {
    #[serde(default = "default_false")]
    pub enabled: bool,
    #[serde(default)]
    pub ipv6: Ipv6Policy,
    #[serde(default = "default_true")]
    pub bypass_cn: bool,
    #[serde(default = "default_tproxy_port")]
    pub tproxy_port: u16,
    #[serde(default = "default_dns_port")]
    pub dns_port: u16,
    #[serde(default = "default_mixed_port")]
    pub mixed_port: u16,
    #[serde(default = "default_fwmark")]
    pub fwmark: u32,
    #[serde(default = "default_routing_mark")]
    pub routing_mark: u32,
    #[serde(default)]
    pub lan_cidrs: Vec<String>,
    #[serde(default)]
    pub lan_ipv6_cidrs: Vec<String>,
    #[serde(default)]
    pub docker_cidrs: Vec<String>,
    #[serde(default)]
    pub docker_ipv6_cidrs: Vec<String>,
    #[serde(default)]
    pub bypass_marks: Vec<MarkMatch>,
    #[serde(default)]
    pub dns_bypass_gids: Vec<u32>,
    #[serde(default)]
    pub cn_ip_urls: Vec<String>,
    #[serde(default)]
    pub cn_ipv6_urls: Vec<String>,
    #[serde(default = "default_cn_ip_refresh_interval_secs")]
    pub cn_ip_refresh_interval_secs: u64,
    #[serde(default = "default_rule_priority")]
    pub rule_priority: u32,

    // Scope controls
    #[serde(default = "default_true")]
    pub lan: bool,
    #[serde(default = "default_true")]
    pub local: bool,
    #[serde(default = "default_false")]
    pub docker: bool,

    // Traffic controls
    #[serde(default = "default_true")]
    pub tcp: bool,
    #[serde(default = "default_false")]
    pub udp: bool,
    #[serde(default)]
    pub ports: PortsFilter,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            ipv6: Ipv6Policy::Passthrough,
            bypass_cn: true,
            tproxy_port: 7893,
            dns_port: 1053,
            mixed_port: 7890,
            fwmark: default_fwmark(),
            routing_mark: 0x67890,
            lan_cidrs: Vec::new(),
            lan_ipv6_cidrs: Vec::new(),
            docker_cidrs: Vec::new(),
            docker_ipv6_cidrs: Vec::new(),
            bypass_marks: Vec::new(),
            dns_bypass_gids: Vec::new(),
            cn_ip_urls: Vec::new(),
            cn_ipv6_urls: Vec::new(),
            cn_ip_refresh_interval_secs: default_cn_ip_refresh_interval_secs(),
            rule_priority: default_rule_priority(),
            lan: true,
            local: true,
            docker: false,
            tcp: true,
            udp: false,
            ports: PortsFilter::Common,
        }
    }
}

fn default_fwmark() -> u32 {
    0x67891
}

fn default_true() -> bool {
    true
}

fn default_false() -> bool {
    false
}

fn default_tproxy_port() -> u16 {
    7893
}

fn default_dns_port() -> u16 {
    1053
}

fn default_mixed_port() -> u16 {
    7890
}

fn default_routing_mark() -> u32 {
    0x67890
}

fn default_refresh_interval_secs() -> u64 {
    24 * 60 * 60
}

fn default_hosts_paths() -> Vec<PathBuf> {
    vec![PathBuf::from("/etc/hosts")]
}

fn default_cn_ip_refresh_interval_secs() -> u64 {
    7 * 24 * 60 * 60
}

fn default_rule_priority() -> u32 {
    1000
}

impl NetworkSettings {
    pub fn validate(&self) -> Result<()> {
        if self.fwmark == self.routing_mark {
            return Err(CantoError::Config(
                "network.fwmark and network.routing_mark must be different".to_string(),
            ));
        }
        if !self.lan && !self.local && !self.docker {
            return Err(CantoError::Config(
                "at least one of network.lan, network.local, or network.docker must be enabled when network.enabled is true".to_string(),
            ));
        }
        if !self.tcp && !self.udp {
            return Err(CantoError::Config(
                "at least one of network.tcp or network.udp must be enabled when network.enabled is true".to_string(),
            ));
        }
        if self.rule_priority < 2 || self.rule_priority > 32765 {
            return Err(CantoError::Config(
                "network.rule_priority must be between 2 and 32765".to_string(),
            ));
        }
        if !self.docker_cidrs.is_empty() {
            crate::config::cidr::validate_ipv4_cidrs(&self.docker_cidrs, "network.docker_cidrs")?;
        }
        if !self.docker_ipv6_cidrs.is_empty() {
            crate::config::cidr::validate_ipv6_cidrs(
                &self.docker_ipv6_cidrs,
                "network.docker_ipv6_cidrs",
            )?;
        }
        if !self.lan_ipv6_cidrs.is_empty() {
            crate::config::cidr::validate_ipv6_cidrs(
                &self.lan_ipv6_cidrs,
                "network.lan_ipv6_cidrs",
            )?;
        }
        crate::network::cnip::validate_cn_ip_urls(&self.cn_ip_urls)?;
        crate::network::cnip::validate_cn_ip_urls_for_field(
            &self.cn_ipv6_urls,
            "network.cn_ipv6_urls",
        )?;
        for mark in &self.bypass_marks {
            if let Some(mask) = mark.mask {
                if mask == 0 {
                    return Err(CantoError::Config(format!(
                        "mark mask must not be zero in network.bypass_marks: {mark}"
                    )));
                }
                if (mark.value & !mask) != 0 {
                    return Err(CantoError::Config(format!(
                        "mark value has bits outside mask in network.bypass_marks: {mark}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Returns whether network capture should be applied.
    ///
    /// `--no-network` and `enabled = false` skip capture. Enabled capture
    /// installs tproxy nftables and policy routing.
    pub fn should_apply_capture(&self, no_network: bool) -> Result<bool> {
        if no_network || !self.enabled {
            return Ok(false);
        }
        self.validate()?;
        Ok(true)
    }
}

impl Settings {
    /// Load bootstrap settings from an explicit file or standard search paths,
    /// then apply bootstrap `CANTO_*` environment overrides.
    ///
    /// Callers must invoke `settings.validate()` (after applying any CLI overrides such as
    /// `canto run --gateway-web`).
    pub fn load(custom_path: Option<&Path>) -> Result<Self> {
        let mut settings = Self::load_without_env(custom_path)?;
        settings.apply_env_overrides()?;
        Ok(settings)
    }

    pub fn validate(&self) -> Result<()> {
        self.web.validate()
    }

    fn load_without_env(custom_path: Option<&Path>) -> Result<Self> {
        if let Some(path) = custom_path {
            return Self::from_file(path);
        }

        // Standard lookup order
        let candidate_paths = [
            PathBuf::from("canto.toml"),
            PathBuf::from("/etc/canto/canto.toml"),
        ];

        for path in &candidate_paths {
            if path.exists() {
                info!("Loading configuration from {}", path.display());
                return Self::from_file(path);
            }
        }

        // User config directory lookup
        if let Some(config_dir) = dirs::config_dir() {
            let user_canto_toml = config_dir.join("canto").join("canto.toml");
            if user_canto_toml.exists() {
                info!("Loading configuration from {}", user_canto_toml.display());
                return Self::from_file(&user_canto_toml);
            }
        }

        info!("No configuration file found; using defaults");
        Ok(Self::default())
    }

    pub fn apply_env_overrides(&mut self) -> Result<()> {
        self.apply_env_overrides_with(|key| std::env::var(key).ok())
    }

    pub fn apply_env_overrides_with<F>(&mut self, get_var: F) -> Result<()>
    where
        F: Fn(&str) -> Option<String>,
    {
        if let Some(val) = non_empty_env(&get_var, "CANTO_WORK_DIR") {
            self.canto.work_dir = PathBuf::from(val);
        }
        if let Some(val) = non_empty_env(&get_var, "CANTO_WEB_ENABLED") {
            self.web.enabled = parse_bool_env("CANTO_WEB_ENABLED", &val)?;
        }
        if let Some(val) = non_empty_env(&get_var, "CANTO_WEB_STUDIO") {
            self.web.studio = parse_bool_env("CANTO_WEB_STUDIO", &val)?;
        }
        if let Some(val) = non_empty_env(&get_var, "CANTO_WEB_GATEWAY") {
            self.web.gateway = parse_bool_env("CANTO_WEB_GATEWAY", &val)?;
        }
        if let Some(val) = non_empty_env(&get_var, "CANTO_WEB_WAN_ACCESS") {
            self.web.wan_access = parse_bool_env("CANTO_WEB_WAN_ACCESS", &val)?;
        }
        if let Some(val) = non_empty_env(&get_var, "CANTO_WEB_LISTEN") {
            self.web.listen = val;
        }
        if let Some(val) = non_empty_env(&get_var, "CANTO_ADMIN_TOKEN") {
            self.web.admin_token = val;
            self.web.admin_token_from_env = true;
        }
        if let Some(val) = non_empty_env(&get_var, "CANTO_PUBLIC_URL") {
            self.web.public_url = Some(val);
        }
        if let Some(val) = non_empty_env(&get_var, "CANTO_WEB_SOURCE_REFRESH_TTL_SECS") {
            self.web.source_refresh_ttl_secs = val.parse::<u64>().map_err(|e| {
                CantoError::Config(format!(
                    "Invalid CANTO_WEB_SOURCE_REFRESH_TTL_SECS '{val}': {e}"
                ))
            })?;
        }
        Ok(())
    }

    pub fn from_toml_str(content: &str) -> Result<Self> {
        let table: toml::Table = toml::from_str(content)
            .map_err(|e| CantoError::Config(format!("Failed to parse TOML configuration: {e}")))?;
        let mut removed = Vec::new();
        if table.contains_key("singbox") {
            removed.push("[singbox]");
        }
        if table.contains_key("network") {
            removed.push("[network]");
        }
        if !removed.is_empty() {
            return Err(CantoError::Config(format!(
                "Removed legacy section(s) {} found in canto.toml. canto.toml only holds bootstrap settings ([canto] and [web]); migrate gateway settings to work_dir/gateway.json",
                removed.join(" and ")
            )));
        }
        toml::from_str(content)
            .map_err(|e| CantoError::Config(format!("Failed to parse TOML configuration: {e}")))
    }

    pub fn from_file(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path).map_err(|e| {
            CantoError::Config(format!(
                "Failed to read configuration file at '{}': {e}",
                path.display()
            ))
        })?;

        Self::from_toml_str(&content).map_err(|e| {
            CantoError::Config(format!(
                "Invalid bootstrap configuration at '{}': {e}",
                path.display()
            ))
        })
    }

    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self)
            .map_err(|e| CantoError::Config(format!("Failed to serialize settings to TOML: {e}")))
    }
}

fn non_empty_env<F>(get_var: &F, key: &str) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    get_var(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn parse_bool_env(key: &str, raw: &str) -> Result<bool> {
    match raw.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(CantoError::Config(format!(
            "Invalid boolean value '{raw}' for {key}; expected true/false, 1/0, yes/no, or on/off"
        ))),
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
