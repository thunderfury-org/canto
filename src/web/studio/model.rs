use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{CantoError, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Subscription,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SourceStatus {
    #[default]
    Idle,
    Active,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSource {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default)]
    pub status: SourceStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_updated: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default)]
    pub node_count: usize,
    #[serde(default)]
    pub nodes: Vec<Value>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        alias = "exclude_protocols"
    )]
    pub exclude_protocols: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "include_pattern"
    )]
    pub include_pattern: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "exclude_pattern"
    )]
    pub exclude_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", alias = "rename_rules")]
    pub rename_rules: Vec<RenameRule>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "prefix")]
    pub prefix: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        alias = "custom_tags"
    )]
    pub custom_tags: BTreeMap<String, String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "refresh_interval_secs"
    )]
    pub refresh_interval_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameRule {
    pub pattern: String,
    pub replacement: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterReason {
    #[serde(rename = "协议黑名单")]
    ProtocolBlacklisted,
    #[serde(rename = "未命中包含")]
    UnmatchedInclude,
    #[serde(rename = "命中排除")]
    MatchedExclude,
}

impl FilterReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ProtocolBlacklisted => "协议黑名单",
            Self::UnmatchedInclude => "未命中包含",
            Self::MatchedExclude => "命中排除",
        }
    }
}

pub fn strip_leading_case_flag(mut s: &str) -> &str {
    s = s.trim();
    while s.starts_with("(?i)") {
        s = s[4..].trim();
    }
    s
}

pub fn validate_filter_regex(pattern: &str) -> std::result::Result<(), String> {
    let p = strip_leading_case_flag(pattern);
    if p.is_empty() {
        return Ok(());
    }
    regex::RegexBuilder::new(p)
        .case_insensitive(true)
        .build()
        .map(|_| ())
        .map_err(|err| err.to_string())
}

pub fn normalize_pattern(val: Option<String>) -> Option<String> {
    val.and_then(|raw| {
        let stripped = strip_leading_case_flag(&raw);
        if stripped.is_empty() {
            None
        } else {
            Some(stripped.to_string())
        }
    })
}

pub fn normalize_protocols(protocols: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for p in protocols {
        let trimmed = p.trim().to_ascii_lowercase();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    }
    out
}

pub fn validate_rename_regex(pattern: &str) -> std::result::Result<(), String> {
    let p = strip_leading_case_flag(pattern);
    if p.is_empty() {
        return Err("pattern cannot be empty".to_string());
    }
    regex::RegexBuilder::new(p)
        .case_insensitive(true)
        .build()
        .map(|_| ())
        .map_err(|err| err.to_string())
}

pub fn normalize_prefix(val: Option<String>) -> Option<String> {
    match val {
        Some(s) if !s.is_empty() => Some(s),
        _ => None,
    }
}

pub fn normalize_rename_rules(rules: Vec<RenameRule>) -> Vec<RenameRule> {
    rules
        .into_iter()
        .map(|rule| RenameRule {
            pattern: strip_leading_case_flag(&rule.pattern).to_string(),
            replacement: rule.replacement,
        })
        .collect()
}

pub fn normalize_custom_tags(map: BTreeMap<String, String>) -> BTreeMap<String, String> {
    map.into_iter()
        .filter_map(|(k, v)| {
            let trimmed_val = v.trim();
            if k.is_empty() || trimmed_val.is_empty() {
                None
            } else {
                Some((k, trimmed_val.to_string()))
            }
        })
        .collect()
}

impl NodeSource {
    pub fn sync_counts(&mut self) {
        self.node_count = self.nodes.len();
    }

    pub fn mark_active(&mut self, nodes: Vec<Value>) {
        self.nodes = nodes;
        self.status = SourceStatus::Active;
        self.last_error = None;
        self.last_updated = Some(now_rfc3339());
        self.sync_counts();
    }

    pub fn mark_error(&mut self, error: String) {
        self.status = SourceStatus::Error;
        self.last_error = Some(error);
        self.sync_counts();
    }

    pub fn classify_node(&self, node: &Value) -> Option<FilterReason> {
        let exclude_protocols: std::collections::HashSet<String> = self
            .exclude_protocols
            .iter()
            .map(|p| p.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .collect();

        let typ = node
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase();
        if exclude_protocols.contains(&typ) {
            return Some(FilterReason::ProtocolBlacklisted);
        }

        let tag = node.get("tag").and_then(Value::as_str).unwrap_or("");

        if let Some(p) = self.include_pattern.as_deref() {
            let stripped = strip_leading_case_flag(p);
            if !stripped.is_empty()
                && let Ok(re) = regex::RegexBuilder::new(stripped)
                    .case_insensitive(true)
                    .build()
                && !re.is_match(tag)
            {
                return Some(FilterReason::UnmatchedInclude);
            }
        }

        if let Some(p) = self.exclude_pattern.as_deref() {
            let stripped = strip_leading_case_flag(p);
            if !stripped.is_empty()
                && let Ok(re) = regex::RegexBuilder::new(stripped)
                    .case_insensitive(true)
                    .build()
                && re.is_match(tag)
            {
                return Some(FilterReason::MatchedExclude);
            }
        }

        None
    }

    pub fn effective_nodes(&self) -> Vec<Value> {
        // Step 0: Filter determination on raw nodes
        let filtered_nodes: Vec<&Value> = self
            .nodes
            .iter()
            .filter(|node| self.classify_node(node).is_none())
            .collect();

        // Precompile valid rename rules
        let compiled_rules: Vec<(regex::Regex, &str)> = self
            .rename_rules
            .iter()
            .filter_map(|rule| {
                let p = strip_leading_case_flag(&rule.pattern);
                if p.is_empty() {
                    return None;
                }
                regex::RegexBuilder::new(p)
                    .case_insensitive(true)
                    .build()
                    .ok()
                    .map(|re| (re, rule.replacement.as_str()))
            })
            .collect();

        // Step 1: Sequential batch regex replacement
        // Step 1.5: Single-node custom rename override
        // Step 2: Prefix prepending (preserving trailing spaces)
        let mut staged_tags: Vec<String> = Vec::with_capacity(filtered_nodes.len());
        for node in &filtered_nodes {
            let original_tag = node.get("tag").and_then(Value::as_str).unwrap_or("");
            let mut tag = original_tag.to_string();
            for (re, replacement) in &compiled_rules {
                let replaced = re.replace_all(&tag, *replacement);
                if !replaced.trim().is_empty() {
                    tag = replaced.into_owned();
                }
            }
            if let Some(custom) = self.custom_tags.get(original_tag) {
                let trimmed = custom.trim();
                if !trimmed.is_empty() {
                    tag = trimmed.to_string();
                }
            }
            if let Some(prefix) = self.prefix.as_deref()
                && !prefix.is_empty()
            {
                tag = format!("{prefix}{tag}");
            }
            staged_tags.push(tag);
        }

        // Step 3: Intra-source duplicate disambiguation in original node order
        let mut seen_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        let mut used_tags: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut out = Vec::with_capacity(filtered_nodes.len());

        for (node, base_tag) in filtered_nodes.into_iter().zip(staged_tags) {
            let count = seen_counts.entry(base_tag.clone()).or_insert(0);
            *count += 1;

            let final_tag = if *count == 1 && !used_tags.contains(&base_tag) {
                used_tags.insert(base_tag.clone());
                base_tag
            } else {
                let mut suffix_idx = if *count == 1 { 2 } else { *count };
                loop {
                    let candidate = format!("{base_tag}-{suffix_idx}");
                    if !used_tags.contains(&candidate) {
                        used_tags.insert(candidate.clone());
                        break candidate;
                    }
                    suffix_idx += 1;
                }
            };

            let mut node_clone = node.clone();
            if let Some(obj) = node_clone.as_object_mut() {
                obj.insert("tag".to_string(), Value::String(final_tag));
            }
            out.push(node_clone);
        }

        out
    }

    pub fn effective_node_count(&self) -> usize {
        self.effective_nodes().len()
    }

    /// Resolves the effective auto-refresh TTL (in seconds) for this source.
    /// Returns `None` for manual sources or when auto-refresh is disabled (`0`).
    pub fn effective_refresh_ttl_secs(&self, default_ttl_secs: u64) -> Option<u64> {
        if self.kind != SourceKind::Subscription {
            return None;
        }
        let ttl = self.refresh_interval_secs.unwrap_or(default_ttl_secs);
        if ttl == 0 { None } else { Some(ttl) }
    }

    /// Returns `true` if this subscription source is due for a lazy refresh at `now_unix_secs`.
    pub fn is_refresh_due(&self, default_ttl_secs: u64, now_unix_secs: u64) -> bool {
        let Some(ttl_secs) = self.effective_refresh_ttl_secs(default_ttl_secs) else {
            return false;
        };
        let Some(updated_secs) = self
            .last_updated
            .as_deref()
            .and_then(parse_rfc3339_unix_secs)
        else {
            return true;
        };
        now_unix_secs.saturating_sub(updated_secs) >= ttl_secs
    }
}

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

pub fn new_template_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("tpl_{nanos:x}")
}

pub fn new_profile_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("prof_{nanos:x}")
}

pub fn new_profile_token() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|err| CantoError::Web(format!("failed to generate profile token: {err}")))?;
    Ok(format!("tok_{}", hex_encode(&bytes)))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

pub fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn validate_template_content(content: &Value) -> std::result::Result<(), String> {
    let Some(obj) = content.as_object() else {
        return Err("content must be a JSON object".to_string());
    };

    if obj.contains_key("outbounds") {
        return Err(
            "content.outbounds is removed; define policy_groups and node_groups instead"
                .to_string(),
        );
    }
    if obj.contains_key("http_clients") {
        return Err("content.http_clients is generated during compilation".to_string());
    }

    validate_optional_object(obj, "log")?;
    validate_optional_object(obj, "experimental")?;
    validate_optional_object(obj, "dns")?;
    validate_optional_object(obj, "route")?;
    validate_optional_object(obj, "ntp")?;
    validate_optional_object(obj, "certificate")?;
    validate_optional_array_of_objects(obj, "inbounds")?;
    validate_optional_array_of_objects(obj, "endpoints")?;
    validate_optional_array_of_objects(obj, "services")?;
    validate_optional_array_of_objects(obj, "node_groups")?;
    validate_optional_array_of_objects(obj, "policy_groups")?;
    validate_optional_array_of_objects(obj, "rule_sets")?;

    let endpoint_tags = collect_endpoint_tags(obj)?;
    let node_group_tags = validate_node_groups(obj, &endpoint_tags)?;
    let (policy_group_tags, _) = validate_policy_groups(obj, &node_group_tags, &endpoint_tags)?;

    let mut outbound_targets = policy_group_tags;
    outbound_targets.extend(node_group_tags);
    outbound_targets.extend(endpoint_tags);

    validate_inbounds(obj)?;
    validate_experimental(obj)?;
    let defined_rule_set_tags = validate_rule_sets(obj, &outbound_targets)?;
    let dns_server_tags = validate_dns(obj, &outbound_targets, &defined_rule_set_tags)?;
    validate_route(
        obj,
        &outbound_targets,
        &dns_server_tags,
        &defined_rule_set_tags,
    )?;

    Ok(())
}

fn collect_endpoint_tags(
    obj: &serde_json::Map<String, Value>,
) -> std::result::Result<std::collections::HashSet<String>, String> {
    let mut tags = std::collections::HashSet::new();
    let Some(endpoints) = obj.get("endpoints").and_then(Value::as_array) else {
        return Ok(tags);
    };
    for endpoint in endpoints {
        let Some(item) = endpoint.as_object() else {
            return Err("content.endpoints entries must be objects".to_string());
        };
        let tag = item
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if tag.is_empty() {
            return Err("content.endpoints entries must have non-empty tag".to_string());
        }
        let typ = item
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if typ.is_empty() {
            return Err(format!("endpoint '{tag}' must have non-empty type"));
        }
        if !tags.insert(tag.to_string()) {
            return Err(format!("duplicate endpoint tag '{tag}'"));
        }
    }
    Ok(tags)
}

fn validate_node_groups(
    obj: &serde_json::Map<String, Value>,
    endpoint_tags: &std::collections::HashSet<String>,
) -> std::result::Result<std::collections::HashSet<String>, String> {
    let mut node_group_tags = std::collections::HashSet::new();
    let Some(node_groups) = obj.get("node_groups").and_then(Value::as_array) else {
        return Ok(node_group_tags);
    };

    for group in node_groups {
        let Some(item) = group.as_object() else {
            return Err("content.node_groups entries must be objects".to_string());
        };
        let tag = item
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if tag.is_empty() {
            return Err("node group must have a non-empty tag".to_string());
        }
        if endpoint_tags.contains(tag) {
            return Err(format!("node group tag '{tag}' collides with endpoint tag"));
        }
        if !node_group_tags.insert(tag.to_string()) {
            return Err(format!("duplicate node group tag '{tag}'"));
        }
        let typ = item
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if !matches!(typ, "selector" | "urltest") {
            return Err(format!(
                "node group '{tag}' has unsupported type '{typ}'; must be selector or urltest"
            ));
        }
        let Some(targets) = item.get("outbounds").and_then(Value::as_array) else {
            return Err(format!(
                "node group '{tag}' outbounds must be an array of strings"
            ));
        };
        if targets.is_empty() {
            return Err(format!("node group '{tag}' outbounds cannot be empty"));
        }
        for target_val in targets {
            let Some(target) = target_val.as_str() else {
                return Err(format!(
                    "node group '{tag}' outbounds must be an array of strings"
                ));
            };
            let trimmed = target.trim();
            if !trimmed.starts_with('{') || !trimmed.ends_with('}') || trimmed.len() < 2 {
                return Err(format!(
                    "node group '{tag}' outbound '{target}' must be a regex pattern enclosed in '{{...}}'"
                ));
            }
            let pattern = trimmed[1..trimmed.len() - 1].trim();
            if pattern.is_empty() {
                return Err(format!(
                    "node group '{tag}' outbound pattern cannot be empty"
                ));
            }
            regex::RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .map_err(|err| {
                    format!("node group '{tag}' has invalid regex pattern '{pattern}': {err}")
                })?;
        }
    }

    Ok(node_group_tags)
}

fn validate_policy_groups(
    obj: &serde_json::Map<String, Value>,
    node_group_tags: &std::collections::HashSet<String>,
    endpoint_tags: &std::collections::HashSet<String>,
) -> std::result::Result<
    (
        std::collections::HashSet<String>,
        std::collections::HashSet<String>,
    ),
    String,
> {
    let Some(policy_groups) = obj.get("policy_groups").and_then(Value::as_array) else {
        return Err("policy_groups must include at least one 'direct' entry".to_string());
    };

    let mut policy_group_tags = std::collections::HashSet::new();
    let mut direct_tags = std::collections::HashSet::new();

    // Pass 1: Validate tags, uniqueness, types, and collect direct tags
    for group in policy_groups {
        let Some(item) = group.as_object() else {
            return Err("content.policy_groups entries must be objects".to_string());
        };
        let tag = item
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if tag.is_empty() {
            return Err("policy group must have a non-empty tag".to_string());
        }
        if node_group_tags.contains(tag) {
            return Err(format!(
                "policy group tag '{tag}' collides with node group tag"
            ));
        }
        if endpoint_tags.contains(tag) {
            return Err(format!(
                "policy group tag '{tag}' collides with endpoint tag"
            ));
        }
        if !policy_group_tags.insert(tag.to_string()) {
            return Err(format!("duplicate policy group tag '{tag}'"));
        }
        let typ = item
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if typ.is_empty() {
            return Err(format!("policy group '{tag}' must have a non-empty type"));
        }
        if typ == "block" {
            return Err(format!(
                "policy group '{tag}' uses removed type 'block'; reject is a route action"
            ));
        }
        if typ == "direct" {
            direct_tags.insert(tag.to_string());
        } else if !matches!(typ, "selector" | "urltest") {
            return Err(format!(
                "policy group '{tag}' has unsupported type '{typ}'; must be selector, urltest, or direct"
            ));
        }
    }

    if direct_tags.is_empty() {
        return Err("policy_groups must include at least one 'direct' entry".to_string());
    }

    // Pass 2: Validate selector/urltest candidate targets and selector.default
    for group in policy_groups {
        let Some(item) = group.as_object() else {
            continue;
        };
        let typ = item
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if typ == "direct" {
            continue;
        }
        let tag = item
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let Some(targets) = item.get("outbounds").and_then(Value::as_array) else {
            return Err(format!(
                "policy group '{tag}' outbounds must be an array of strings"
            ));
        };
        if targets.is_empty() {
            return Err(format!("policy group '{tag}' outbounds cannot be empty"));
        }
        let mut target_set = std::collections::HashSet::new();
        for target_val in targets {
            let Some(target) = target_val.as_str() else {
                return Err(format!(
                    "policy group '{tag}' outbounds must be an array of strings"
                ));
            };
            if target.starts_with('{') && target.ends_with('}') {
                return Err(format!(
                    "policy group '{tag}' cannot contain regex pattern '{target}'; candidates must be node groups, endpoints, or direct outbounds"
                ));
            }
            let is_allowed = node_group_tags.contains(target)
                || direct_tags.contains(target)
                || endpoint_tags.contains(target);
            if !is_allowed {
                return Err(format!(
                    "policy group '{tag}' references unknown target '{target}'; candidates must be node groups, endpoints, or direct outbounds"
                ));
            }
            target_set.insert(target);
        }
        if typ == "selector"
            && let Some(default_val) = item.get("default")
            && !default_val.is_null()
        {
            let Some(default_tag) = default_val.as_str().map(str::trim) else {
                return Err(format!(
                    "policy group '{tag}' default must be a string outbound tag"
                ));
            };
            if default_tag.is_empty() || !target_set.contains(default_tag) {
                return Err(format!(
                    "policy group '{tag}' default '{default_tag}' must belong to its outbounds"
                ));
            }
        }
    }

    Ok((policy_group_tags, direct_tags))
}

fn validate_inbounds(obj: &serde_json::Map<String, Value>) -> std::result::Result<(), String> {
    let Some(inbounds) = obj.get("inbounds").and_then(Value::as_array) else {
        return Ok(());
    };
    let mut tags = std::collections::HashSet::new();
    for inbound in inbounds {
        let Some(item) = inbound.as_object() else {
            return Err("content.inbounds entries must be objects".to_string());
        };
        let tag = item
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if tag.is_empty() {
            return Err("content.inbounds entries must have non-empty tag".to_string());
        }
        if !tags.insert(tag.to_string()) {
            return Err(format!("duplicate inbound tag '{tag}'"));
        }
        let typ = item
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if typ.is_empty() {
            return Err(format!("inbound '{tag}' must have non-empty type"));
        }
        for removed in ["sniff", "sniff_override_destination", "domain_strategy"] {
            if item.contains_key(removed) {
                return Err(format!(
                    "inbound '{tag}' uses removed sing-box field '{removed}'"
                ));
            }
        }
        if typ == "tun" {
            for removed in ["inet4_address", "inet6_address"] {
                if item.contains_key(removed) {
                    return Err(format!(
                        "tun inbound '{tag}' uses removed sing-box field '{removed}'; use 'address'"
                    ));
                }
            }
        }
        if let Some(tls) = item.get("tls").and_then(Value::as_object)
            && tls.contains_key("acme")
        {
            return Err(format!(
                "inbound '{tag}' uses removed sing-box field 'tls.acme'"
            ));
        }
    }
    Ok(())
}

fn validate_experimental(obj: &serde_json::Map<String, Value>) -> std::result::Result<(), String> {
    let Some(exp) = obj.get("experimental").and_then(Value::as_object) else {
        return Ok(());
    };
    if let Some(cache_file) = exp.get("cache_file").and_then(Value::as_object) {
        for removed in ["store_rdrc", "rdrc_timeout"] {
            if cache_file.contains_key(removed) {
                return Err(format!(
                    "experimental.cache_file uses removed sing-box 1.14 field '{removed}'"
                ));
            }
        }
    }
    Ok(())
}

fn validate_rule_sets(
    obj: &serde_json::Map<String, Value>,
    outbound_targets: &std::collections::HashSet<String>,
) -> std::result::Result<std::collections::HashSet<String>, String> {
    let mut defined_rule_set_tags = std::collections::HashSet::new();
    let Some(rule_sets) = obj.get("rule_sets").and_then(Value::as_array) else {
        return Ok(defined_rule_set_tags);
    };

    for rs in rule_sets {
        let Some(item) = rs.as_object() else {
            return Err("content.rule_sets entries must be objects".to_string());
        };
        let typ = item
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if !matches!(typ, "remote" | "local" | "inline") {
            return Err(format!(
                "rule_set entry has unsupported type '{typ}'; must be remote, local, or inline"
            ));
        }

        let mut tags = Vec::new();
        if let Some(tag_str) = item.get("tag").and_then(Value::as_str) {
            let trimmed = tag_str.trim();
            if trimmed.is_empty() {
                return Err("rule_set tag cannot be empty".to_string());
            }
            tags.push(trimmed.to_string());
        } else if let Some(tag_arr) = item.get("tag").and_then(Value::as_array) {
            for t in tag_arr {
                let Some(s) = t.as_str().map(str::trim) else {
                    return Err("rule_set tag array elements must be strings".to_string());
                };
                if s.is_empty() {
                    return Err("rule_set tag element cannot be empty".to_string());
                }
                tags.push(s.to_string());
            }
        } else {
            return Err("rule_set entry must have a tag string or array of tags".to_string());
        }

        if let Some(format_val) = item.get("format") {
            let format = format_val.as_str().map(str::trim).unwrap_or("");
            if !matches!(format, "binary" | "source") {
                return Err(format!(
                    "rule_set format '{format}' must be 'binary' or 'source'"
                ));
            }
        }

        match typ {
            "remote" => {
                let url = item
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if url.is_empty() {
                    return Err("remote rule_set entry must have a non-empty url".to_string());
                }
                if tags.len() > 1 && !url.contains("{tag}") {
                    return Err(
                        "multi-tag remote rule_set url must contain '{tag}' placeholder"
                            .to_string(),
                    );
                }
            }
            "local" => {
                let path = item
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if path.is_empty() {
                    return Err("local rule_set entry must have a non-empty path".to_string());
                }
                if !item.get("format").is_some_and(|v| v.as_str().is_some()) {
                    return Err("local rule_set entry must specify format".to_string());
                }
            }
            "inline" if !item.get("rules").is_some_and(Value::is_array) => {
                return Err("inline rule_set entry must have a rules array".to_string());
            }
            _ => {}
        }

        for tag in tags {
            if !defined_rule_set_tags.insert(tag.clone()) {
                return Err(format!("duplicate rule_set tag '{tag}'"));
            }
        }
        validate_rule_source_http_client(item, outbound_targets)?;
    }

    Ok(defined_rule_set_tags)
}

fn validate_dns(
    obj: &serde_json::Map<String, Value>,
    outbound_targets: &std::collections::HashSet<String>,
    defined_rule_set_tags: &std::collections::HashSet<String>,
) -> std::result::Result<std::collections::HashSet<String>, String> {
    let mut dns_server_tags = std::collections::HashSet::new();
    let Some(dns_obj) = obj.get("dns").and_then(Value::as_object) else {
        return Ok(dns_server_tags);
    };

    if dns_obj.contains_key("independent_cache") {
        return Err("dns.independent_cache is removed in sing-box 1.14".to_string());
    }
    if dns_obj.contains_key("fakeip") {
        return Err(
            "dns.fakeip is removed in sing-box 1.14; use a server with type 'fakeip' in dns.servers"
                .to_string(),
        );
    }

    if let Some(servers_val) = dns_obj.get("servers") {
        let Some(servers) = servers_val.as_array() else {
            return Err("content.dns.servers must be an array".to_string());
        };
        for server in servers {
            let Some(item) = server.as_object() else {
                return Err("content.dns.servers entries must be objects".to_string());
            };
            let tag = item
                .get("tag")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if tag.is_empty() {
                return Err("dns server must have a non-empty tag".to_string());
            }
            if item.contains_key("address") {
                return Err(format!(
                    "dns server '{tag}' uses removed legacy field 'address'; use sing-box 1.14 server 'type' format"
                ));
            }
            let typ = item
                .get("type")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if typ.is_empty() {
                return Err(format!("dns server '{tag}' must have a non-empty type"));
            }
            if matches!(
                typ,
                "local" | "hosts" | "dhcp" | "fakeip" | "tailscale" | "resolved"
            ) {
                if let Some(server_val) = item.get("server")
                    && !server_val.is_null()
                    && server_val.as_str() != Some("")
                {
                    return Err(format!(
                        "dns server '{tag}' of type '{typ}' must not set 'server'"
                    ));
                }
                if let Some(port_val) = item.get("server_port")
                    && !port_val.is_null()
                {
                    return Err(format!(
                        "dns server '{tag}' of type '{typ}' must not set 'server_port'"
                    ));
                }
            }
            if !dns_server_tags.insert(tag.to_string()) {
                return Err(format!("duplicate dns server tag '{tag}'"));
            }
        }

        for server in servers {
            let Some(item) = server.as_object() else {
                continue;
            };
            let tag = item
                .get("tag")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if let Some(detour_val) = item.get("detour")
                && !detour_val.is_null()
            {
                let Some(detour) = detour_val.as_str() else {
                    return Err(format!("dns server '{tag}' detour must be a string"));
                };
                if !detour.is_empty() && !outbound_targets.contains(detour) {
                    return Err(format!(
                        "dns server '{tag}' detour references undefined outbound '{detour}'"
                    ));
                }
            }
            if let Some(resolver_val) = item.get("domain_resolver")
                && !resolver_val.is_null()
            {
                let resolver_tag =
                    extract_domain_resolver_tag(resolver_val, &format!("dns server '{tag}'"))?;
                if resolver_tag == tag {
                    return Err(format!(
                        "dns server '{tag}' domain_resolver cannot reference itself"
                    ));
                }
                if !dns_server_tags.contains(&resolver_tag) {
                    return Err(format!(
                        "dns server '{tag}' domain_resolver references undefined dns server '{resolver_tag}'"
                    ));
                }
            }
        }
    }

    if let Some(final_val) = dns_obj.get("final")
        && !final_val.is_null()
    {
        let Some(final_tag) = final_val.as_str() else {
            return Err("dns.final must be a string".to_string());
        };
        if final_tag.trim().is_empty() || !dns_server_tags.contains(final_tag) {
            return Err(format!(
                "dns.final references undefined dns server '{final_tag}'"
            ));
        }
    }

    if let Some(rules_val) = dns_obj.get("rules") {
        let Some(rules) = rules_val.as_array() else {
            return Err("content.dns.rules must be an array".to_string());
        };
        validate_rule_tree(rules, &mut |rule_obj| {
            if rule_obj.contains_key("outbound") {
                return Err(
                    "dns rule uses removed field 'outbound'; migrate to route/dns 1.14 rules"
                        .to_string(),
                );
            }
            if let Some(target_rs) = rule_obj.get("rule_set") {
                validate_rule_set_reference(target_rs, defined_rule_set_tags, "dns rule")?;
            }
            let action = rule_obj
                .get("action")
                .and_then(Value::as_str)
                .map(str::trim);
            if let Some(action) = action
                && !matches!(
                    action,
                    "route" | "route-options" | "reject" | "predefined" | "evaluate"
                )
            {
                return Err(format!("dns rule has unsupported action '{action}'"));
            }
            if action == Some("predefined") {
                let rcode = rule_obj
                    .get("rcode")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if rcode.is_empty() {
                    return Err("dns rule with action 'predefined' requires 'rcode'".to_string());
                }
            }
            let needs_server = action.is_none() || action == Some("route");
            if let Some(server_val) = rule_obj.get("server")
                && !server_val.is_null()
            {
                let Some(server_tag) = server_val.as_str() else {
                    return Err("dns rule server must be a string".to_string());
                };
                if server_tag.is_empty() {
                    if needs_server {
                        return Err("dns rule must specify a target server".to_string());
                    }
                } else if !dns_server_tags.contains(server_tag) {
                    return Err(format!(
                        "dns rule references undefined dns server '{server_tag}'"
                    ));
                }
            } else if needs_server {
                return Err("dns rule must specify a target server".to_string());
            }
            Ok(())
        })?;
    }

    Ok(dns_server_tags)
}

fn validate_route(
    obj: &serde_json::Map<String, Value>,
    outbound_targets: &std::collections::HashSet<String>,
    dns_server_tags: &std::collections::HashSet<String>,
    defined_rule_set_tags: &std::collections::HashSet<String>,
) -> std::result::Result<(), String> {
    let Some(route_obj) = obj.get("route").and_then(Value::as_object) else {
        return Ok(());
    };

    if route_obj.contains_key("rule_set") {
        return Err("route.rule_set is removed; define rule_sets at template root".to_string());
    }
    if route_obj.contains_key("default_http_client") {
        return Err("route.default_http_client is generated during compilation".to_string());
    }

    if let Some(final_val) = route_obj.get("final")
        && !final_val.is_null()
    {
        let Some(final_tag) = final_val.as_str() else {
            return Err("route.final must be a string".to_string());
        };
        if final_tag.trim().is_empty() || !outbound_targets.contains(final_tag) {
            return Err(format!(
                "route.final references undefined outbound '{final_tag}'"
            ));
        }
    }

    if let Some(resolver_val) = route_obj.get("default_domain_resolver")
        && !resolver_val.is_null()
    {
        let resolver_tag =
            extract_domain_resolver_tag(resolver_val, "route.default_domain_resolver")?;
        if !dns_server_tags.contains(&resolver_tag) {
            return Err(format!(
                "route.default_domain_resolver references undefined dns server '{resolver_tag}'"
            ));
        }
    }

    if let Some(rules_val) = route_obj.get("rules") {
        let Some(rules) = rules_val.as_array() else {
            return Err("content.route.rules must be an array".to_string());
        };
        validate_rule_tree(rules, &mut |rule_obj| {
            if let Some(target_rs) = rule_obj.get("rule_set") {
                validate_rule_set_reference(target_rs, defined_rule_set_tags, "route rule")?;
            }
            let action = rule_obj
                .get("action")
                .and_then(Value::as_str)
                .map(str::trim);
            if let Some(action) = action
                && !matches!(
                    action,
                    "route"
                        | "route-options"
                        | "reject"
                        | "hijack-dns"
                        | "sniff"
                        | "resolve"
                        | "bypass"
                )
            {
                return Err(format!("route rule has unsupported action '{action}'"));
            }
            if let Some(outbound_val) = rule_obj.get("outbound")
                && !outbound_val.is_null()
            {
                let Some(outbound) = outbound_val.as_str() else {
                    return Err("route rule outbound must be a string".to_string());
                };
                if outbound.trim().is_empty() || !outbound_targets.contains(outbound) {
                    return Err(format!(
                        "route rule references undefined outbound '{outbound}'"
                    ));
                }
            } else if action.is_none() || action == Some("route") {
                return Err("route rule must specify a target outbound".to_string());
            }
            if action == Some("resolve")
                && let Some(server_val) = rule_obj.get("server")
                && !server_val.is_null()
            {
                let Some(server_tag) = server_val.as_str() else {
                    return Err("route resolve rule server must be a string".to_string());
                };
                if server_tag.trim().is_empty() || !dns_server_tags.contains(server_tag) {
                    return Err(format!(
                        "route resolve rule references undefined dns server '{server_tag}'"
                    ));
                }
            }
            Ok(())
        })?;
    }

    Ok(())
}

fn validate_rule_tree<F>(rules: &[Value], validate_leaf: &mut F) -> std::result::Result<(), String>
where
    F: FnMut(&serde_json::Map<String, Value>) -> std::result::Result<(), String>,
{
    for rule in rules {
        let Some(rule_obj) = rule.as_object() else {
            return Err("rule entries must be objects".to_string());
        };
        validate_leaf(rule_obj)?;
        if rule_obj.get("type").and_then(Value::as_str).map(str::trim) == Some("logical") {
            let Some(sub_rules) = rule_obj.get("rules").and_then(Value::as_array) else {
                return Err("logical rule must contain a 'rules' array".to_string());
            };
            validate_logical_subrules(sub_rules, validate_leaf)?;
        }
    }
    Ok(())
}

fn validate_logical_subrules<F>(
    rules: &[Value],
    validate_leaf: &mut F,
) -> std::result::Result<(), String>
where
    F: FnMut(&serde_json::Map<String, Value>) -> std::result::Result<(), String>,
{
    for rule in rules {
        let Some(rule_obj) = rule.as_object() else {
            return Err("logical sub-rule entries must be objects".to_string());
        };
        if let Some(target_rs) = rule_obj.get("rule_set") {
            let mut proxy = serde_json::Map::new();
            proxy.insert("rule_set".to_string(), target_rs.clone());
            proxy.insert(
                "action".to_string(),
                Value::String("route-options".to_string()),
            );
            validate_leaf(&proxy)?;
        }
        if rule_obj.get("type").and_then(Value::as_str).map(str::trim) == Some("logical") {
            let Some(sub_rules) = rule_obj.get("rules").and_then(Value::as_array) else {
                return Err("logical rule must contain a 'rules' array".to_string());
            };
            validate_logical_subrules(sub_rules, validate_leaf)?;
        }
    }
    Ok(())
}

fn extract_domain_resolver_tag(val: &Value, scope: &str) -> std::result::Result<String, String> {
    if let Some(s) = val.as_str() {
        if s.trim().is_empty() {
            return Err(format!("{scope} domain_resolver cannot be empty"));
        }
        return Ok(s.to_string());
    }
    if let Some(obj) = val.as_object() {
        let server = obj.get("server").and_then(Value::as_str).unwrap_or("");
        if server.trim().is_empty() {
            return Err(format!(
                "{scope} domain_resolver object must have non-empty 'server'"
            ));
        }
        return Ok(server.to_string());
    }
    Err(format!(
        "{scope} domain_resolver must be a string or an object with 'server'"
    ))
}

fn validate_rule_source_http_client(
    item: &serde_json::Map<String, Value>,
    outbound_targets: &std::collections::HashSet<String>,
) -> std::result::Result<(), String> {
    if item.contains_key("download_detour") {
        return Err("rule source uses removed field 'download_detour'".to_string());
    }
    let Some(client) = item.get("http_client") else {
        return Ok(());
    };
    if client.is_null() {
        return Ok(());
    }
    let detour = client
        .as_object()
        .and_then(|obj| obj.get("detour"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if detour.trim().is_empty() || client.as_object().is_none_or(|obj| obj.len() != 1) {
        return Err("rule source http_client must be { \"detour\": \"<outbound>\" }".to_string());
    }
    if !outbound_targets.contains(detour) {
        return Err(format!(
            "rule source http_client.detour references undefined outbound '{detour}'"
        ));
    }
    Ok(())
}

fn validate_rule_set_reference(
    val: &Value,
    defined: &std::collections::HashSet<String>,
    scope: &str,
) -> std::result::Result<(), String> {
    if let Some(tag) = val.as_str() {
        if !tag.trim().is_empty() && !defined.contains(tag) {
            return Err(format!("{scope} references undefined rule_set '{tag}'"));
        }
    } else if let Some(arr) = val.as_array() {
        for item in arr {
            let Some(tag) = item.as_str() else {
                return Err(format!("{scope} rule_set array elements must be strings"));
            };
            if !tag.trim().is_empty() && !defined.contains(tag) {
                return Err(format!("{scope} references undefined rule_set '{tag}'"));
            }
        }
    } else {
        return Err(format!(
            "{scope} rule_set must be a string or array of strings"
        ));
    }
    Ok(())
}

fn validate_optional_object(
    obj: &serde_json::Map<String, Value>,
    key: &str,
) -> std::result::Result<(), String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(_)) => Ok(()),
        Some(_) => Err(format!("content.{key} must be an object")),
    }
}

fn validate_optional_array_of_objects(
    obj: &serde_json::Map<String, Value>,
    key: &str,
) -> std::result::Result<(), String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Array(arr)) => {
            if arr.iter().any(|item| !item.is_object()) {
                return Err(format!("content.{key} entries must be objects"));
            }
            Ok(())
        }
        Some(_) => Err(format!("content.{key} must be an array")),
    }
}

pub fn new_source_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("src_{nanos:x}")
}

pub fn now_rfc3339() -> String {
    let secs = now_unix_secs();
    format_unix_utc(secs)
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parses an RFC 3339 UTC/offset timestamp (`YYYY-MM-DDTHH:MM:SS[...](Z|+HH:MM|-HH:MM)`) into Unix seconds.
pub fn parse_rfc3339_unix_secs(raw: &str) -> Option<u64> {
    let s = raw.trim();
    let t_pos = s.find(['T', 't'])?;
    let date_part = &s[..t_pos];
    let time_and_tz = &s[t_pos + 1..];

    let mut date_parts = date_part.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let (time_part, tz_offset_secs): (&str, i64) =
        if let Some(stripped) = time_and_tz.strip_suffix(['Z', 'z']) {
            (stripped, 0)
        } else {
            let pos = time_and_tz.rfind(['+', '-'])?;
            let tz = &time_and_tz[pos..];
            let sign: i64 = if tz.starts_with('+') { 1 } else { -1 };
            let tz_digits = &tz[1..];
            let (hh_str, mm_str) = tz_digits.split_once(':')?;
            let hh: i64 = hh_str.parse().ok()?;
            let mm: i64 = mm_str.parse().ok()?;
            if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
                return None;
            }
            (&time_and_tz[..pos], sign * (hh * 3600 + mm * 60))
        };

    let base_time = time_part.split('.').next()?;
    let mut time_parts = base_time.split(':');
    let hour: u64 = time_parts.next()?.parse().ok()?;
    let min: u64 = time_parts.next()?.parse().ok()?;
    let sec: u64 = time_parts.next()?.parse().ok()?;
    if time_parts.next().is_some() || hour > 23 || min > 59 || sec > 59 {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let unix =
        days * 86400 + (hour as i64) * 3600 + (min as i64) * 60 + (sec as i64) - tz_offset_secs;
    u64::try_from(unix).ok()
}

/// Inverse of `civil_from_days`. Howard Hinnant's algorithm.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + (doe as i64) - 719468
}

fn format_unix_utc(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// Unix epoch day 0 = 1970-01-01. Algorithm by Howard Hinnant.
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_formats_unix_epoch() {
        assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_704_067_200), "2024-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_704_067_261), "2024-01-01T00:01:01Z");
        assert_eq!(
            parse_rfc3339_unix_secs("2024-01-01T00:01:01Z"),
            Some(1_704_067_261)
        );
        assert_eq!(
            parse_rfc3339_unix_secs("2024-01-01T08:01:01+08:00"),
            Some(1_704_067_261)
        );
        assert_eq!(
            parse_rfc3339_unix_secs("2024-01-01T00:01:01.123Z"),
            Some(1_704_067_261)
        );
    }

    #[test]
    fn test_source_refresh_due_and_ttl_inheritance() {
        let mut src = NodeSource {
            id: "src_ttl".to_string(),
            name: "TTL".to_string(),
            kind: SourceKind::Subscription,
            url: Some("https://example.com/sub".to_string()),
            content: None,
            status: Default::default(),
            last_updated: None,
            last_error: None,
            node_count: 0,
            nodes: Vec::new(),
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };
        assert_eq!(src.effective_refresh_ttl_secs(3600), Some(3600));
        assert!(src.is_refresh_due(3600, 1_704_067_200));

        // Inherits global disabled (0)
        assert_eq!(src.effective_refresh_ttl_secs(0), None);
        assert!(!src.is_refresh_due(0, 1_704_067_200));

        // Per-source override beats global 0
        src.refresh_interval_secs = Some(600);
        assert_eq!(src.effective_refresh_ttl_secs(0), Some(600));

        src.last_updated = Some(format_unix_utc(1_704_067_200));
        assert!(!src.is_refresh_due(0, 1_704_067_200 + 599));
        assert!(src.is_refresh_due(0, 1_704_067_200 + 600));

        // Per-source disabled (0) beats global 3600
        src.refresh_interval_secs = Some(0);
        assert_eq!(src.effective_refresh_ttl_secs(3600), None);
        assert!(!src.is_refresh_due(3600, 1_704_067_200 + 99999));

        // Manual sources never auto-refresh
        src.kind = SourceKind::Manual;
        src.refresh_interval_secs = Some(60);
        assert_eq!(src.effective_refresh_ttl_secs(3600), None);
        assert!(!src.is_refresh_due(3600, 1_704_067_200 + 99999));
    }

    #[test]
    fn test_validates_template_content_shape() {
        use serde_json::json;

        assert!(validate_template_content(&json!([])).is_err());
        // Missing policy_groups direct entry must be rejected
        assert!(validate_template_content(&json!({})).is_err());
        assert!(
            validate_template_content(&json!({
                "log": { "level": "warn" },
                "endpoints": [{ "type": "tailscale", "tag": "ts-ep" }],
                "node_groups": [{
                    "type": "urltest",
                    "tag": "香港节点",
                    "outbounds": ["{(?i)(港|hk)}"]
                }],
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    {
                        "type": "selector",
                        "tag": "默认策略",
                        "outbounds": ["香港节点", "ts-ep", "直连"],
                        "default": "香港节点"
                    }
                ]
            }))
            .is_ok()
        );
        // content.outbounds is removed (ADR 0015 / 0021)
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "outbounds": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        // content.http_clients & route.default_http_client are compiler-owned
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "http_clients": [{ "tag": "http-直连", "detour": "直连" }]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "route": { "default_http_client": "http-直连" }
            }))
            .is_err()
        );
        // route.rule_set is removed (ADR 0014 / 0021)
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "route": { "rule_set": [{ "type": "remote", "tag": "cn", "url": "https://example.com/cn.srs" }] }
            }))
            .is_err()
        );
        // block in policy_groups is removed (ADR 0018)
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "block", "tag": "block" }
                ]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["block"] }
                ]
            }))
            .is_err()
        );
        // magic "直连" without actual direct entry must be rejected
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "direct-out" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["直连"] }
                ]
            }))
            .is_err()
        );
        // selector default must exist in outbounds
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["直连"], "default": "missing" }
                ]
            }))
            .is_err()
        );
        // rule_sets http_client validation (empty detour & dangling detour)
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "rule_sets": [{
                    "type": "remote",
                    "tag": "cn",
                    "url": "https://example.com/cn.srs",
                    "http_client": { "detour": "" }
                }]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "rule_sets": [{
                    "type": "remote",
                    "tag": "cn",
                    "url": "https://example.com/cn.srs",
                    "http_client": { "detour": "MISSING" }
                }]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "node_groups": [{ "type": "urltest", "tag": "ALL", "outbounds": ["{.*}"] }],
                "rule_sets": [{
                    "type": "remote",
                    "tag": "cn",
                    "url": "https://example.com/cn.srs",
                    "http_client": { "detour": "ALL" }
                }]
            }))
            .is_ok()
        );
        // policy group with non-string target must be rejected
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": [1] }
                ]
            }))
            .is_err()
        );
        // policy group with regex pattern must be rejected
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["{(?i)hk}"] }
                ]
            }))
            .is_err()
        );
        // policy group referencing unknown node group must be rejected
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["unknown_group"] }
                ]
            }))
            .is_err()
        );
        // tag collision between policy group and node group must be rejected
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "urltest", "tag": "hk", "outbounds": ["{(?i)hk}"] }],
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "hk", "outbounds": ["直连"] }
                ]
            }))
            .is_err()
        );
        // tag collision with endpoints must be rejected
        assert!(
            validate_template_content(&json!({
                "endpoints": [{ "type": "tailscale", "tag": "ts-ep" }],
                "node_groups": [{ "type": "urltest", "tag": "ts-ep", "outbounds": ["{.*}"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        // node group type must be selector or urltest, outbounds non-empty
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "direct", "tag": "hk", "outbounds": ["{(?i)hk}"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "urltest", "tag": "hk", "outbounds": [] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        // node group with non-braced target must be rejected
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "urltest", "tag": "hk", "outbounds": ["hk-01"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        // node group with invalid regex pattern must be rejected
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "urltest", "tag": "hk", "outbounds": ["{[}"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        // node group with empty pattern must be rejected
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "urltest", "tag": "hk", "outbounds": ["{}"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        // valid rule_sets with multi-tag, dns, and logical route/dns references
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "rule_sets": [
                    {
                        "tag": ["cn", "apple"],
                        "type": "remote",
                        "format": "binary",
                        "url": "https://example.com/{tag}.srs"
                    },
                    {
                        "tag": "ai",
                        "type": "remote",
                        "format": "binary",
                        "url": "https://example.com/ai.srs"
                    }
                ],
                "route": {
                    "default_domain_resolver": "dns_direct",
                    "rules": [
                        { "rule_set": ["cn", "ai"], "outbound": "direct" },
                        {
                            "type": "logical",
                            "mode": "and",
                            "rules": [{ "rule_set": ["apple"] }],
                            "outbound": "direct"
                        }
                    ],
                    "final": "direct"
                },
                "dns": {
                    "servers": [{ "tag": "dns_direct", "type": "local" }],
                    "rules": [
                        { "rule_set": "apple", "server": "dns_direct" },
                        {
                            "type": "logical",
                            "mode": "or",
                            "rules": [{ "rule_set": ["cn"] }],
                            "server": "dns_direct"
                        }
                    ],
                    "final": "dns_direct"
                }
            }))
            .is_ok()
        );

        // duplicate rule_set tag rejected
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "rule_sets": [
                    { "tag": ["cn", "ai"], "type": "remote", "url": "https://example.com/{tag}.srs" },
                    { "tag": "cn", "type": "remote", "url": "https://example.com/cn.srs" }
                ]
            }))
            .is_err()
        );

        // route rule (including nested logical rule) referencing undefined rule_set or outbound rejected
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "rule_sets": [
                    { "tag": "cn", "type": "remote", "url": "https://example.com/cn.srs" }
                ],
                "route": {
                    "rules": [
                        {
                            "type": "logical",
                            "mode": "and",
                            "rules": [{ "rule_set": ["unknown_tag"] }],
                            "outbound": "direct"
                        }
                    ]
                }
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "route": {
                    "rules": [{ "protocol": "quic", "outbound": "block" }]
                }
            }))
            .is_err()
        );

        // dns 1.14 removed fields and dangling refs rejected
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "dns": { "independent_cache": true }
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "dns": { "fakeip": { "enabled": true } }
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "dns": { "servers": [{ "tag": "dns_1", "address": "1.1.1.1" }] }
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "dns": {
                    "servers": [{ "tag": "dns_1", "type": "https", "server": "1.1.1.1", "domain_resolver": "dns_1" }]
                }
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "dns": {
                    "servers": [{ "tag": "dns_1", "type": "local" }],
                    "rules": [{ "rule_set": ["unknown_tag"], "server": "dns_1" }]
                }
            }))
            .is_err()
        );

        // inbound & experimental 1.14 removed fields rejected
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "inbounds": [{ "type": "tun", "tag": "tun-in", "inet4_address": "172.19.0.1/30" }]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "inbounds": [{ "type": "mixed", "tag": "mixed-in", "sniff": true }]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "direct" }],
                "experimental": { "cache_file": { "enabled": true, "store_rdrc": true } }
            }))
            .is_err()
        );

        assert!(!is_safe_id("../etc/passwd"));
        assert!(is_safe_id("tpl_abc-1"));
    }

    #[test]
    fn test_node_source_backward_compatibility() {
        let raw_json = r#"{
            "id": "src_legacy",
            "name": "Legacy Source",
            "type": "subscription",
            "url": "https://example.com/sub",
            "status": "active",
            "nodeCount": 2,
            "nodes": [
                { "tag": "HK-01", "type": "vless" },
                { "tag": "JP-01", "type": "vmess" }
            ]
        }"#;
        let source: NodeSource = serde_json::from_str(raw_json).unwrap();
        assert!(source.exclude_protocols.is_empty());
        assert!(source.include_pattern.is_none());
        assert!(source.exclude_pattern.is_none());
        assert!(source.rename_rules.is_empty());
        assert!(source.prefix.is_none());
        assert!(source.custom_tags.is_empty());
        assert_eq!(source.effective_nodes().len(), 2);
    }

    #[test]
    fn test_validate_filter_regex() {
        assert!(validate_filter_regex("").is_ok());
        assert!(validate_filter_regex("(?i)(港|hk)").is_ok());
        assert!(validate_filter_regex("(hk").is_err());
        // Lookaround rejected
        assert!(validate_filter_regex("^(?!.*(官网)).*").is_err());
        assert!(validate_filter_regex("(?=.*hk)").is_err());
        // Backreference rejected
        assert!(validate_filter_regex(r"(a)\1").is_err());
    }

    #[test]
    fn test_node_filtering_priority() {
        let source = NodeSource {
            id: "src_test".to_string(),
            name: "Test".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: None,
            status: Default::default(),
            last_updated: None,
            last_error: None,
            node_count: 4,
            nodes: vec![
                serde_json::json!({ "tag": "HK-01 [官网]", "type": "vmess" }),
                serde_json::json!({ "tag": "JP-01", "type": "trojan" }),
                serde_json::json!({ "tag": "HK-02 [官网]", "type": "vless" }),
                serde_json::json!({ "tag": "HK-03 专线", "type": "vless" }),
            ],
            exclude_protocols: vec!["vmess".to_string()],
            include_pattern: Some("(?i)hk".to_string()),
            exclude_pattern: Some("(?i)官网".to_string()),
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };
        // 1. HK-01 [官网] (vmess): matches exclude_pattern AND matches include, but vmess is blacklisted!
        assert_eq!(
            source.classify_node(&source.nodes[0]),
            Some(FilterReason::ProtocolBlacklisted)
        );
        // 2. JP-01 (trojan): not in blacklist, but tag doesn't match "hk"
        assert_eq!(
            source.classify_node(&source.nodes[1]),
            Some(FilterReason::UnmatchedInclude)
        );
        // 3. HK-02 [官网] (vless): matches "hk", but contains "官网"
        assert_eq!(
            source.classify_node(&source.nodes[2]),
            Some(FilterReason::MatchedExclude)
        );
        // 4. HK-03 专线 (vless): passes all
        assert_eq!(source.classify_node(&source.nodes[3]), None);

        let effective = source.effective_nodes();
        assert_eq!(effective.len(), 1);
        assert_eq!(effective[0]["tag"], "HK-03 专线");
        assert_eq!(source.effective_node_count(), 1);
    }

    #[test]
    fn test_validate_rename_regex() {
        assert!(validate_rename_regex("(?i)hk").is_ok());
        assert!(validate_rename_regex("(hk").is_err());
        assert!(validate_rename_regex("").is_err());
        assert!(validate_rename_regex("   ").is_err());
        assert!(validate_rename_regex("(?i)").is_err());
        // Lookaround rejected by regex crate
        assert!(validate_rename_regex("^(?!.*(官网)).*").is_err());
        // Backreference rejected
        assert!(validate_rename_regex(r"(a)\1").is_err());
    }

    #[test]
    fn test_pipeline_order_filter_rename_prefix_disambiguate() {
        let source = NodeSource {
            id: "src_pipeline".to_string(),
            name: "Pipeline Test".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: None,
            status: Default::default(),
            last_updated: None,
            last_error: None,
            node_count: 5,
            nodes: vec![
                serde_json::json!({ "tag": "HK-01 [官网]", "type": "vmess", "server": "1.1.1.1" }), // filtered by protocol
                serde_json::json!({ "tag": "JP-01", "type": "vless", "server": "2.2.2.2" }), // filtered by include pattern
                serde_json::json!({ "tag": "HK-01", "type": "vless", "server": "3.3.3.3" }), // passes filter
                serde_json::json!({ "tag": "HK-02", "type": "vless", "server": "4.4.4.4" }), // passes filter
                serde_json::json!({ "tag": "HK-03", "type": "vless", "server": "5.5.5.5" }), // passes filter
            ],
            exclude_protocols: vec!["vmess".to_string()],
            include_pattern: Some("(?i)hk".to_string()),
            exclude_pattern: None,
            rename_rules: vec![
                // 1. Rename all HK-\d+ to "香港"
                RenameRule {
                    pattern: r"(?i)hk-\d+".to_string(),
                    replacement: "香港".to_string(),
                },
                // 2. Empty replacement check: this rule tries to blank out the string, must fall back!
                RenameRule {
                    pattern: ".*".to_string(),
                    replacement: "   ".to_string(),
                },
            ],
            // Prefix with trailing space
            prefix: Some("[主力] ".to_string()),
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };

        let effective = source.effective_nodes();
        assert_eq!(effective.len(), 3);

        // Verification of Step 1 (rename to "香港"), Step 2 (prefix "[主力] "), and Step 3 (disambiguate -2, -3)
        assert_eq!(effective[0]["tag"], "[主力] 香港");
        assert_eq!(effective[1]["tag"], "[主力] 香港-2");
        assert_eq!(effective[2]["tag"], "[主力] 香港-3");

        // Raw nodes must remain untouched
        assert_eq!(source.nodes[2]["tag"], "HK-01");
        assert_eq!(source.nodes[3]["tag"], "HK-02");
        assert_eq!(source.nodes[4]["tag"], "HK-03");
    }

    #[test]
    fn test_pipeline_disambiguation_with_existing_suffix() {
        let source = NodeSource {
            id: "src_collision".to_string(),
            name: "Collision Test".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: None,
            status: Default::default(),
            last_updated: None,
            last_error: None,
            node_count: 3,
            nodes: vec![
                serde_json::json!({ "tag": "HK", "type": "vless" }),
                serde_json::json!({ "tag": "HK-2", "type": "vless" }),
                serde_json::json!({ "tag": "HK", "type": "vless" }),
            ],
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: None,
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };

        let effective = source.effective_nodes();
        assert_eq!(effective.len(), 3);
        // Node 0 -> "HK"
        // Node 1 -> "HK-2"
        // Node 2 -> "HK" duplicate, attempts "HK-2" (already used), advances to "HK-3"
        assert_eq!(effective[0]["tag"], "HK");
        assert_eq!(effective[1]["tag"], "HK-2");
        assert_eq!(effective[2]["tag"], "HK-3");
    }

    #[test]
    fn test_capture_group_replacement() {
        let source = NodeSource {
            id: "src_cg".to_string(),
            name: "Capture Group".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: None,
            status: Default::default(),
            last_updated: None,
            last_error: None,
            node_count: 2,
            nodes: vec![
                serde_json::json!({ "tag": "HK 01", "type": "vless" }),
                serde_json::json!({ "tag": "US - 05", "type": "vless" }),
            ],
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: vec![RenameRule {
                pattern: r"(?i)([a-z]+)\s*[-]?\s*(\d+)".to_string(),
                replacement: "[$1] #$2".to_string(),
            }],
            prefix: Some("Node: ".to_string()),
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };

        let effective = source.effective_nodes();
        assert_eq!(effective.len(), 2);
        assert_eq!(effective[0]["tag"], "Node: [HK] #01");
        assert_eq!(effective[1]["tag"], "Node: [US] #05");
    }

    #[test]
    fn test_single_node_custom_rename_overrides_batch_regex() {
        let mut custom_tags = std::collections::BTreeMap::new();
        custom_tags.insert("HK-01".to_string(), "香港专线 A".to_string());
        custom_tags.insert("HK-03".to_string(), "   ".to_string()); // blank, should fall back
        custom_tags.insert("Unmatched-Tag".to_string(), "无效节点名".to_string()); // unmatched, retained without error

        let source = NodeSource {
            id: "src_custom_rename".to_string(),
            name: "Custom Rename Test".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: None,
            status: Default::default(),
            last_updated: None,
            last_error: None,
            node_count: 3,
            nodes: vec![
                serde_json::json!({ "tag": "HK-01", "type": "vless" }),
                serde_json::json!({ "tag": "HK-02", "type": "vless" }),
                serde_json::json!({ "tag": "HK-03", "type": "vless" }),
            ],
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: vec![RenameRule {
                pattern: r"(?i)hk-(\d+)".to_string(),
                replacement: "香港 $1".to_string(),
            }],
            prefix: Some("[主力] ".to_string()),
            custom_tags,
            refresh_interval_secs: None,
        };

        let effective = source.effective_nodes();
        assert_eq!(effective.len(), 3);
        // Node 1: custom override "香港专线 A" beats batch replace "香港 01", then prefix added
        assert_eq!(effective[0]["tag"], "[主力] 香港专线 A");
        // Node 2: no custom override, uses batch replace "香港 02", then prefix added
        assert_eq!(effective[1]["tag"], "[主力] 香港 02");
        // Node 3: blank custom override falls back to batch replace "香港 03", then prefix added
        assert_eq!(effective[2]["tag"], "[主力] 香港 03");
    }

    #[test]
    fn test_single_node_custom_rename_disambiguation() {
        let mut custom_tags = std::collections::BTreeMap::new();
        custom_tags.insert("HK-01".to_string(), "香港".to_string());
        custom_tags.insert("HK-02".to_string(), "香港".to_string());

        let source = NodeSource {
            id: "src_custom_collision".to_string(),
            name: "Custom Collision".to_string(),
            kind: SourceKind::Manual,
            url: None,
            content: None,
            status: Default::default(),
            last_updated: None,
            last_error: None,
            node_count: 2,
            nodes: vec![
                serde_json::json!({ "tag": "HK-01", "type": "vless" }),
                serde_json::json!({ "tag": "HK-02", "type": "vless" }),
            ],
            exclude_protocols: Vec::new(),
            include_pattern: None,
            exclude_pattern: None,
            rename_rules: Vec::new(),
            prefix: Some("Node: ".to_string()),
            custom_tags,
            refresh_interval_secs: None,
        };

        let effective = source.effective_nodes();
        assert_eq!(effective.len(), 2);
        assert_eq!(effective[0]["tag"], "Node: 香港");
        assert_eq!(effective[1]["tag"], "Node: 香港-2");
    }

    #[test]
    fn test_strict_dns_server_required_and_nested_logical_and_whitespace() {
        let missing_dns_server = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "udp", "server": "223.5.5.5" }],
                "rules": [{ "domain": ["example.com"] }]
            }
        });
        assert!(validate_template_content(&missing_dns_server).is_err());

        let bad_nested_logical = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "route": {
                "rules": [{
                    "type": "logical",
                    "mode": "and",
                    "rules": [{ "type": "logical", "mode": "or" }],
                    "outbound": "直连"
                }]
            }
        });
        assert!(validate_template_content(&bad_nested_logical).is_err());

        let padded_outbound = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "route": {
                "rules": [{ "ip_is_private": true, "outbound": " 直连 " }]
            }
        });
        assert!(validate_template_content(&padded_outbound).is_err());
    }

    #[test]
    fn test_validates_dns_server_detour() {
        let empty_detour = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [
                    {
                        "tag": "dns_direct",
                        "type": "https",
                        "server": "doh.pub",
                        "domain_resolver": "dns_resolver",
                        "detour": ""
                    },
                    { "tag": "dns_resolver", "type": "udp", "server": "223.5.5.5" }
                ]
            }
        });
        assert!(validate_template_content(&empty_detour).is_ok());

        let null_detour = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local", "detour": null }]
            }
        });
        assert!(validate_template_content(&null_detour).is_ok());

        let whitespace_detour = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local", "detour": "   " }]
            }
        });
        assert!(validate_template_content(&whitespace_detour).is_err());

        let undefined_detour = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local", "detour": "MISSING" }]
            }
        });
        assert!(validate_template_content(&undefined_detour).is_err());
    }

    #[test]
    fn test_validates_dns_rule_server_with_non_route_actions() {
        let empty_server_on_predefined = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local" }],
                "rules": [
                    {
                        "domain_keyword": ["_dns-sd._udp"],
                        "action": "predefined",
                        "rcode": "NXDOMAIN",
                        "server": ""
                    },
                    {
                        "domain": ["ads.example"],
                        "action": "reject",
                        "server": null
                    }
                ]
            }
        });
        assert!(validate_template_content(&empty_server_on_predefined).is_ok());

        let empty_server_on_route = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local" }],
                "rules": [{ "domain": ["example.com"], "server": "" }]
            }
        });
        assert!(validate_template_content(&empty_server_on_route).is_err());

        let empty_server_on_explicit_route = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local" }],
                "rules": [{ "domain": ["example.com"], "action": "route", "server": "" }]
            }
        });
        assert!(validate_template_content(&empty_server_on_explicit_route).is_err());

        let whitespace_server_on_predefined = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local" }],
                "rules": [{ "action": "predefined", "rcode": "NXDOMAIN", "server": "   " }]
            }
        });
        assert!(validate_template_content(&whitespace_server_on_predefined).is_err());

        let undefined_server_on_predefined = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [{ "tag": "dns_direct", "type": "local" }],
                "rules": [{ "action": "predefined", "rcode": "NXDOMAIN", "server": "MISSING" }]
            }
        });
        assert!(validate_template_content(&undefined_server_on_predefined).is_err());
    }

    #[test]
    fn test_rejects_server_address_on_non_address_dns_types() {
        for (typ, field, value) in [
            ("fakeip", "server", serde_json::json!("1.1.1.1")),
            ("local", "server", serde_json::json!("1.1.1.1")),
            ("dhcp", "server_port", serde_json::json!(53)),
            ("hosts", "server", serde_json::json!("   ")),
        ] {
            let payload = serde_json::json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "dns": {
                    "servers": [{
                        "tag": "dns_bad",
                        "type": typ,
                        field: value,
                    }]
                }
            });
            assert!(
                validate_template_content(&payload).is_err(),
                "expected {typ} with {field} to fail validation"
            );
        }

        let valid = serde_json::json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "dns": {
                "servers": [
                    { "tag": "dns_fakeip", "type": "fakeip", "inet4_range": "198.18.0.0/15" },
                    { "tag": "dns_local", "type": "local" },
                    { "tag": "dns_remote", "type": "https", "server": "1.1.1.1" }
                ]
            }
        });
        assert!(validate_template_content(&valid).is_ok());
    }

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
