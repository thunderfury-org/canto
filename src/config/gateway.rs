use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::config::settings::{NetworkSettings, SingBoxSettings};
use crate::config::source::SourceLocator;
use crate::error::{CantoError, Result};

pub const GATEWAY_CONFIG_FILE: &str = "gateway.json";
const GATEWAY_CONFIG_TMP_FILE: &str = ".gateway.json.next";

pub fn gateway_config_path(work_dir: &Path) -> PathBuf {
    work_dir.join(GATEWAY_CONFIG_FILE)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GatewayConfig {
    pub enabled: bool,
    pub singbox: SingBoxSettings,
    pub network: NetworkSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_api_ui_url: Option<String>,
}

impl GatewayConfig {
    pub fn default_for_work_dir(work_dir: &Path) -> Self {
        Self {
            enabled: false,
            singbox: SingBoxSettings {
                source: String::new(),
                config_path: work_dir.join("config.json"),
                ..SingBoxSettings::default()
            },
            network: NetworkSettings::default(),
            clash_api_ui_url: None,
        }
    }

    pub fn validate_structure(&self) -> Result<()> {
        if self.singbox.binary.as_os_str().is_empty() {
            return Err(CantoError::Config(
                "singbox.binary in gateway.json must not be empty".to_string(),
            ));
        }
        if self.singbox.config_path.as_os_str().is_empty() {
            return Err(CantoError::Config(
                "singbox.config_path in gateway.json must not be empty".to_string(),
            ));
        }
        self.singbox.update.validate()?;
        self.network.validate()?;
        if let Some(ref url) = self.clash_api_ui_url {
            validate_clash_api_ui_url(url)?;
        }
        Ok(())
    }

    pub fn validate_for_start(&self) -> Result<()> {
        self.validate_structure()?;
        SourceLocator::parse(&self.singbox.source)?;
        Ok(())
    }
}

fn validate_clash_api_ui_url(raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CantoError::Config(
            "clash_api_ui_url must not be empty when specified".to_string(),
        ));
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(CantoError::Config(format!(
            "invalid clash_api_ui_url (contains whitespace): '{trimmed}'"
        )));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| CantoError::Config(format!("invalid clash_api_ui_url '{trimmed}': {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(CantoError::Config(format!(
            "clash_api_ui_url must use http:// or https:// with a host: '{trimmed}'"
        )));
    }
    Ok(())
}

pub fn load_gateway_config(work_dir: &Path) -> Result<Option<GatewayConfig>> {
    let path = gateway_config_path(work_dir);
    let content = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(CantoError::Config(format!(
                "Failed to read gateway config '{}': {e}",
                path.display()
            )));
        }
    };
    let config: GatewayConfig = serde_json::from_str(&content).map_err(|e| {
        CantoError::Config(format!(
            "Failed to parse gateway config '{}': {e}",
            path.display()
        ))
    })?;
    config.validate_structure().map_err(|e| {
        CantoError::Config(format!("Invalid gateway config '{}': {e}", path.display()))
    })?;
    Ok(Some(config))
}

pub fn require_gateway_config(work_dir: &Path) -> Result<GatewayConfig> {
    let path = gateway_config_path(work_dir);
    load_gateway_config(work_dir)?.ok_or_else(|| {
        CantoError::Config(format!(
            "Gateway config '{}' not found; create work_dir/gateway.json or enable [web].gateway = true to initialize via Web UI",
            path.display()
        ))
    })
}

pub fn save_gateway_config(work_dir: &Path, config: &GatewayConfig) -> Result<PathBuf> {
    config.validate_structure()?;
    fs::create_dir_all(work_dir)?;
    let target = gateway_config_path(work_dir);
    let tmp = work_dir.join(GATEWAY_CONFIG_TMP_FILE);

    let mut payload = serde_json::to_string_pretty(config)?;
    payload.push('\n');

    let write_res = (|| -> Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(payload.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &target)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "canto_gw_cfg_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_gateway_config_atomic_roundtrip_and_missing_file() {
        let dir = temp_dir("roundtrip");
        assert!(load_gateway_config(&dir).unwrap().is_none());
        let missing_err = require_gateway_config(&dir).unwrap_err().to_string();
        assert!(missing_err.contains("gateway.json"), "{missing_err}");

        let mut cfg = GatewayConfig::default_for_work_dir(&dir);
        cfg.enabled = true;
        cfg.singbox.source = "https://example.com/sub.json".to_string();
        cfg.network.enabled = true;
        cfg.network.udp = true;
        cfg.clash_api_ui_url = Some("http://192.168.1.1:9090/ui/#/proxies".to_string());

        let saved_path = save_gateway_config(&dir, &cfg).unwrap();
        assert_eq!(saved_path, gateway_config_path(&dir));
        assert!(!dir.join(GATEWAY_CONFIG_TMP_FILE).exists());

        let loaded = load_gateway_config(&dir).unwrap().unwrap();
        assert_eq!(loaded, cfg);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_gateway_config_validation_for_structure_and_start() {
        let dir = temp_dir("validate");
        let mut cfg = GatewayConfig::default_for_work_dir(&dir);
        cfg.validate_structure().unwrap();
        let start_err = cfg.validate_for_start().unwrap_err().to_string();
        assert!(start_err.contains("gateway.json"), "{start_err}");

        cfg.clash_api_ui_url = Some("ftp://192.168.1.1:9090/ui".to_string());
        assert!(cfg.validate_structure().is_err());

        cfg.clash_api_ui_url = Some("".to_string());
        assert!(cfg.validate_structure().is_err());

        cfg.clash_api_ui_url = Some("https://dash.example.com/ui?host=1#proxies".to_string());
        cfg.singbox.source = "/tmp/source.json".to_string();
        cfg.validate_for_start().unwrap();

        cfg.network.fwmark = cfg.network.routing_mark;
        assert!(save_gateway_config(&dir, &cfg).is_err());
        assert!(!gateway_config_path(&dir).exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
