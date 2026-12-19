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

pub const ROUTE_OVERRIDE_SCALARS: &[&str] =
    &["final", "default_domain_resolver", "auto_detect_interface"];

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleListOverlay {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prepend: Vec<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub append: Vec<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suppress: Vec<Value>,
}

impl RuleListOverlay {
    pub fn is_empty(&self) -> bool {
        self.prepend.is_empty() && self.append.is_empty() && self.suppress.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteOverlay {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scalars: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "RuleListOverlay::is_empty")]
    pub rules: RuleListOverlay,
}

impl RouteOverlay {
    pub fn is_empty(&self) -> bool {
        self.scalars.is_empty() && self.rules.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DnsOverlay {
    #[serde(default, skip_serializing_if = "RuleListOverlay::is_empty")]
    pub rules: RuleListOverlay,
}

impl DnsOverlay {
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

fn is_none_or_empty_route(route: &Option<RouteOverlay>) -> bool {
    route.as_ref().is_none_or(RouteOverlay::is_empty)
}

fn is_none_or_empty_dns(dns: &Option<DnsOverlay>) -> bool {
    dns.as_ref().is_none_or(DnsOverlay::is_empty)
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TemplateOverlay {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modules: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "is_none_or_empty_route")]
    pub route: Option<RouteOverlay>,
    #[serde(default, skip_serializing_if = "is_none_or_empty_dns")]
    pub dns: Option<DnsOverlay>,
}

pub fn normalize_template_overlay(mut overlay: TemplateOverlay) -> TemplateOverlay {
    if overlay.route.as_ref().is_some_and(RouteOverlay::is_empty) {
        overlay.route = None;
    }
    if overlay.dns.as_ref().is_some_and(DnsOverlay::is_empty) {
        overlay.dns = None;
    }
    overlay
}

pub fn canonical_json_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(oa), Value::Object(ob)) => {
            oa.len() == ob.len()
                && oa
                    .iter()
                    .all(|(k, va)| ob.get(k).is_some_and(|vb| canonical_json_equal(va, vb)))
        }
        (Value::Array(aa), Value::Array(ab)) => {
            aa.len() == ab.len()
                && aa
                    .iter()
                    .zip(ab.iter())
                    .all(|(va, vb)| canonical_json_equal(va, vb))
        }
        _ => a == b,
    }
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

fn validate_rule_list_overlay(
    scope: &str,
    rules: &RuleListOverlay,
) -> std::result::Result<(), String> {
    for (field, items) in [
        ("prepend", &rules.prepend),
        ("append", &rules.append),
        ("suppress", &rules.suppress),
    ] {
        if items.iter().any(|item| !item.is_object()) {
            return Err(format!(
                "overlay.{scope}.rules.{field} entries must be objects"
            ));
        }
    }
    Ok(())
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

    if let Some(route) = &overlay.route {
        for (key, val) in &route.scalars {
            if !ROUTE_OVERRIDE_SCALARS.contains(&key.as_str()) {
                return Err(format!("unsupported route overlay scalar '{key}'"));
            }
            match key.as_str() {
                "final" => match val {
                    Value::Null | Value::String(_) => {}
                    _ => {
                        return Err(
                            "overlay.route.scalars.final must be a string or null".to_string()
                        );
                    }
                },
                "default_domain_resolver" => match val {
                    Value::Null | Value::String(_) | Value::Object(_) => {}
                    _ => {
                        return Err(
                            "overlay.route.scalars.default_domain_resolver must be a string, object, or null"
                                .to_string(),
                        );
                    }
                },
                "auto_detect_interface" => match val {
                    Value::Null | Value::Bool(_) => {}
                    _ => {
                        return Err(
                            "overlay.route.scalars.auto_detect_interface must be a boolean or null"
                                .to_string(),
                        );
                    }
                },
                _ => unreachable!(),
            }
        }
        validate_rule_list_overlay("route", &route.rules)?;
    }

    if let Some(dns) = &overlay.dns {
        validate_rule_list_overlay("dns", &dns.rules)?;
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

fn synthesize_rule_list(base_rules: &[Value], overlay: &RuleListOverlay) -> Vec<Value> {
    let mut result =
        Vec::with_capacity(overlay.prepend.len() + base_rules.len() + overlay.append.len());
    result.extend(overlay.prepend.iter().cloned());
    for rule in base_rules {
        let suppressed = overlay
            .suppress
            .iter()
            .any(|sup| canonical_json_equal(rule, sup));
        if !suppressed {
            result.push(rule.clone());
        }
    }
    result.extend(overlay.append.iter().cloned());
    result
}

fn apply_scope_rule_overlay(
    obj: &mut serde_json::Map<String, Value>,
    rules_overlay: &RuleListOverlay,
) {
    if rules_overlay.is_empty() {
        return;
    }
    let had_rules = obj.contains_key("rules");
    let base_rules = obj
        .get("rules")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let next_rules = synthesize_rule_list(base_rules, rules_overlay);
    if had_rules || !next_rules.is_empty() {
        obj.insert("rules".to_string(), Value::Array(next_rules));
    }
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

    if let Some(route_overlay) = &overlay.route
        && !route_overlay.is_empty()
    {
        let had_route = map.contains_key("route");
        let mut route_obj = map
            .get("route")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        for (key, val) in &route_overlay.scalars {
            if !ROUTE_OVERRIDE_SCALARS.contains(&key.as_str()) {
                continue;
            }
            if val.is_null() {
                route_obj.remove(key);
            } else {
                route_obj.insert(key.clone(), val.clone());
            }
        }

        apply_scope_rule_overlay(&mut route_obj, &route_overlay.rules);

        if had_route || !route_obj.is_empty() {
            map.insert("route".to_string(), Value::Object(route_obj));
        }
    }

    if let Some(dns_overlay) = &overlay.dns
        && !dns_overlay.is_empty()
    {
        let had_dns = map.contains_key("dns");
        let mut dns_obj = map
            .get("dns")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        apply_scope_rule_overlay(&mut dns_obj, &dns_overlay.rules);

        if had_dns || !dns_obj.is_empty() {
            map.insert("dns".to_string(), Value::Object(dns_obj));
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
        let overlay = TemplateOverlay {
            modules,
            ..Default::default()
        };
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
                modules: bad_module,
                ..Default::default()
            })
            .is_err()
        );

        let mut bad_type = BTreeMap::new();
        bad_type.insert("inbounds".to_string(), serde_json::json!({}));
        assert!(
            validate_template_overlay(&TemplateOverlay {
                modules: bad_type,
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn test_route_scalars_and_rule_list_overlay_canonical_suppress_synthesis() {
        let base = serde_json::json!({
            "policy_groups": [
                { "type": "direct", "tag": "直连" },
                { "type": "selector", "tag": "默认", "outbounds": ["直连"] }
            ],
            "rule_sets": [
                { "tag": "cn", "type": "remote", "format": "binary", "url": "https://example.com/{tag}.srs" }
            ],
            "dns": {
                "servers": [
                    { "tag": "dns_direct", "type": "local" },
                    { "tag": "dns_proxy", "type": "https", "server": "1.1.1.1" }
                ],
                "final": "dns_direct",
                "rules": [
                    { "domain_keyword": ["stun."], "server": "dns_direct" },
                    { "rule_set": ["cn"], "server": "dns_direct" }
                ]
            },
            "route": {
                "final": "默认",
                "default_domain_resolver": { "server": "dns_direct", "client_subnet": "114.114.114.114" },
                "auto_detect_interface": true,
                "rules": [
                    { "action": "sniff" },
                    { "protocol": "dns", "action": "hijack-dns" },
                    {
                        "type": "logical",
                        "mode": "and",
                        "rules": [
                            { "network": "udp", "port": 443 }
                        ],
                        "action": "reject"
                    },
                    { "rule_set": ["cn"], "outbound": "直连" }
                ]
            }
        });

        // Parse JSON with reversed key order inside suppress (including nested logical sub-rule)
        let overlay_json = serde_json::json!({
            "modules": {},
            "route": {
                "scalars": {
                    "final": "直连",
                    "default_domain_resolver": "dns_proxy",
                    "auto_detect_interface": false
                },
                "rules": {
                    "prepend": [
                        { "wifi_ssid": ["HomeWiFi"], "outbound": "直连" }
                    ],
                    "append": [
                        { "ip_is_private": true, "outbound": "直连" }
                    ],
                    "suppress": [
                        { "action": "hijack-dns", "protocol": "dns" },
                        {
                            "action": "reject",
                            "rules": [
                                { "port": 443, "network": "udp" }
                            ],
                            "mode": "and",
                            "type": "logical"
                        },
                        { "domain": ["stale.example"], "outbound": "直连" }
                    ]
                }
            },
            "dns": {
                "rules": {
                    "prepend": [
                        { "clash_mode": "global", "server": "dns_proxy" }
                    ],
                    "append": [
                        { "domain_suffix": ["local.lan"], "server": "dns_direct" }
                    ],
                    "suppress": [
                        { "server": "dns_direct", "domain_keyword": ["stun."] },
                        { "domain": ["removed-in-base.example"], "server": "dns_direct" }
                    ]
                }
            }
        });

        let overlay: TemplateOverlay = serde_json::from_value(overlay_json).unwrap();
        assert!(validate_template_overlay(&overlay).is_ok());

        // Canonical equality check is key-order independent recursively
        assert!(canonical_json_equal(
            &serde_json::json!({"a": 1, "b": {"y": 2, "x": [1, 2]}}),
            &serde_json::json!({"b": {"x": [1, 2], "y": 2}, "a": 1}),
        ));
        assert!(!canonical_json_equal(
            &serde_json::json!({"x": [1, 2]}),
            &serde_json::json!({"x": [2, 1]}),
        ));

        let synthesized = synthesize_template_content(&base, &overlay);
        assert_eq!(synthesized["route"]["final"], "直连");
        assert_eq!(synthesized["route"]["default_domain_resolver"], "dns_proxy");
        assert_eq!(synthesized["route"]["auto_detect_interface"], false);

        // Route rules order: prepend -> unsuppressed base (sniff, cn) -> append; stale suppress safely ignored
        let route_rules = synthesized["route"]["rules"].as_array().unwrap();
        assert_eq!(route_rules.len(), 4);
        assert_eq!(route_rules[0]["wifi_ssid"], serde_json::json!(["HomeWiFi"]));
        assert_eq!(route_rules[1]["action"], "sniff");
        assert_eq!(route_rules[2]["rule_set"], serde_json::json!(["cn"]));
        assert_eq!(route_rules[3]["ip_is_private"], true);

        // DNS rules order: prepend -> unsuppressed base (cn) -> append; stale suppress safely ignored
        let dns_rules = synthesized["dns"]["rules"].as_array().unwrap();
        assert_eq!(dns_rules.len(), 3);
        assert_eq!(dns_rules[0]["clash_mode"], "global");
        assert_eq!(dns_rules[1]["rule_set"], serde_json::json!(["cn"]));
        assert_eq!(
            dns_rules[2]["domain_suffix"],
            serde_json::json!(["local.lan"])
        );

        assert!(validate_template_content(&synthesized).is_ok());

        // Clearing inherited scalar via null
        let clear_scalar_overlay: TemplateOverlay = serde_json::from_value(serde_json::json!({
            "route": {
                "scalars": {
                    "default_domain_resolver": null
                }
            }
        }))
        .unwrap();
        assert!(validate_template_overlay(&clear_scalar_overlay).is_ok());
        let cleared = synthesize_template_content(&base, &clear_scalar_overlay);
        assert!(cleared["route"].get("default_domain_resolver").is_none());
        assert_eq!(cleared["route"]["final"], "默认");

        // Invalid scalar key / type and non-object rule entries must fail validation
        let bad_scalar: TemplateOverlay = serde_json::from_value(serde_json::json!({
            "route": { "scalars": { "rules": [] } }
        }))
        .unwrap();
        assert!(validate_template_overlay(&bad_scalar).is_err());

        let bad_rule: TemplateOverlay = serde_json::from_value(serde_json::json!({
            "dns": { "rules": { "prepend": ["not-an-object"] } }
        }))
        .unwrap();
        assert!(validate_template_overlay(&bad_rule).is_err());
    }
}
