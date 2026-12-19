use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const WHOLE_OVERRIDE_MODULES: &[&str] = &[
    "inbounds",
    "endpoints",
    "log",
    "experimental",
    "ntp",
    "certificate",
    "services",
];

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TemplateOverlay {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modules: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_template_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<TemplateOverlay>,
    pub content: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_template_id: Option<String>,
}

pub fn validate_template_overlay(overlay: &TemplateOverlay) -> std::result::Result<(), String> {
    for (key, val) in &overlay.modules {
        if !WHOLE_OVERRIDE_MODULES.contains(&key.as_str()) {
            return Err(format!("unsupported overlay module '{key}'"));
        }
        match key.as_str() {
            "inbounds" | "endpoints" => {
                let Some(arr) = val.as_array() else {
                    return Err(format!("overlay.modules.{key} must be an array"));
                };
                if arr.iter().any(|item| !item.is_object()) {
                    return Err(format!("overlay.modules.{key} entries must be objects"));
                }
            }
            "services" => match val {
                Value::Null => {}
                Value::Array(arr) => {
                    if arr.iter().any(|item| !item.is_object()) {
                        return Err("overlay.modules.services entries must be objects".to_string());
                    }
                }
                _ => return Err("overlay.modules.services must be an array or null".to_string()),
            },
            "log" | "experimental" | "ntp" | "certificate" => match val {
                Value::Null | Value::Object(_) => {}
                _ => return Err(format!("overlay.modules.{key} must be an object or null")),
            },
            _ => unreachable!(),
        }
    }
    Ok(())
}

pub fn validate_single_layer_base<'a>(
    base: Option<&'a Template>,
    base_id: &str,
) -> std::result::Result<&'a Template, String> {
    let Some(base) = base else {
        return Err(format!("base template '{base_id}' not found"));
    };
    if base.base_template_id.is_some() {
        return Err(format!(
            "cannot derive from derived template '{base_id}' (single-layer inheritance only)"
        ));
    }
    Ok(base)
}

pub fn synthesize_template_content(base_content: &Value, overlay: &TemplateOverlay) -> Value {
    let mut map = base_content.as_object().cloned().unwrap_or_default();
    for (key, val) in &overlay.modules {
        if !WHOLE_OVERRIDE_MODULES.contains(&key.as_str()) {
            continue;
        }
        if val.is_null() {
            map.remove(key);
        } else {
            map.insert(key.clone(), val.clone());
        }
    }
    Value::Object(map)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub template_id: String,
    #[serde(default)]
    pub source_ids: Vec<String>,
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
}

impl Profile {
    pub fn with_public_url(mut self, base: &str) -> Self {
        let base = base.trim_end_matches('/');
        self.public_url = Some(format!("{base}/sub/{}", self.token));
        self
    }

    pub fn strip_public_url(&mut self) {
        self.public_url = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::validate::validate_template_content;
    use super::*;

    #[test]
    fn test_overlay_validation_and_synthesis_whole_modules() {
        let base = serde_json::json!({
            "log": { "level": "warn", "timestamp": true },
            "inbounds": [{ "type": "tun", "tag": "tun-in" }],
            "endpoints": [{ "type": "tailscale", "tag": "ts-ep" }],
            "ntp": { "enabled": true, "server": "time.apple.com" },
            "policy_groups": [
                { "type": "direct", "tag": "直连" },
                { "type": "selector", "tag": "默认", "outbounds": ["直连"] }
            ],
            "route": { "final": "默认" }
        });

        let mut modules = BTreeMap::new();
        modules.insert("inbounds".to_string(), serde_json::json!([]));
        modules.insert("endpoints".to_string(), serde_json::json!([]));
        modules.insert("log".to_string(), serde_json::json!({ "level": "info" }));
        modules.insert("ntp".to_string(), Value::Null);
        let overlay = TemplateOverlay { modules };
        assert!(validate_template_overlay(&overlay).is_ok());

        let synthesized = synthesize_template_content(&base, &overlay);
        assert_eq!(synthesized["inbounds"], serde_json::json!([]));
        assert_eq!(synthesized["endpoints"], serde_json::json!([]));
        assert_eq!(synthesized["log"], serde_json::json!({ "level": "info" }));
        assert!(synthesized.get("ntp").is_none());
        assert_eq!(synthesized["route"]["final"], "默认");
        assert!(validate_template_content(&synthesized).is_ok());

        let mut bad_module = BTreeMap::new();
        bad_module.insert("route".to_string(), serde_json::json!({}));
        assert!(
            validate_template_overlay(&TemplateOverlay {
                modules: bad_module
            })
            .is_err()
        );

        let mut bad_type = BTreeMap::new();
        bad_type.insert("inbounds".to_string(), serde_json::json!({}));
        assert!(validate_template_overlay(&TemplateOverlay { modules: bad_type }).is_err());
    }
}
