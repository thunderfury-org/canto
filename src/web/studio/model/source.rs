use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use super::time::{now_rfc3339, parse_rfc3339_unix_secs};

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

#[cfg(test)]
mod tests {
    use super::super::time::format_unix_utc;
    use super::*;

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
        assert_eq!(
            source.classify_node(&source.nodes[0]),
            Some(FilterReason::ProtocolBlacklisted)
        );
        assert_eq!(
            source.classify_node(&source.nodes[1]),
            Some(FilterReason::UnmatchedInclude)
        );
        assert_eq!(
            source.classify_node(&source.nodes[2]),
            Some(FilterReason::MatchedExclude)
        );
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
        assert!(validate_rename_regex("^(?!.*(官网)).*").is_err());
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
                serde_json::json!({ "tag": "HK-01 [官网]", "type": "vmess", "server": "1.1.1.1" }),
                serde_json::json!({ "tag": "JP-01", "type": "vless", "server": "2.2.2.2" }),
                serde_json::json!({ "tag": "HK-01", "type": "vless", "server": "3.3.3.3" }),
                serde_json::json!({ "tag": "HK-02", "type": "vless", "server": "4.4.4.4" }),
                serde_json::json!({ "tag": "HK-03", "type": "vless", "server": "5.5.5.5" }),
            ],
            exclude_protocols: vec!["vmess".to_string()],
            include_pattern: Some("(?i)hk".to_string()),
            exclude_pattern: None,
            rename_rules: vec![
                RenameRule {
                    pattern: r"(?i)hk-\d+".to_string(),
                    replacement: "香港".to_string(),
                },
                RenameRule {
                    pattern: ".*".to_string(),
                    replacement: "   ".to_string(),
                },
            ],
            prefix: Some("[主力] ".to_string()),
            custom_tags: Default::default(),
            refresh_interval_secs: None,
        };

        let effective = source.effective_nodes();
        assert_eq!(effective.len(), 3);
        assert_eq!(effective[0]["tag"], "[主力] 香港");
        assert_eq!(effective[1]["tag"], "[主力] 香港-2");
        assert_eq!(effective[2]["tag"], "[主力] 香港-3");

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
        custom_tags.insert("HK-03".to_string(), "   ".to_string());
        custom_tags.insert("Unmatched-Tag".to_string(), "无效节点名".to_string());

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
        assert_eq!(effective[0]["tag"], "[主力] 香港专线 A");
        assert_eq!(effective[1]["tag"], "[主力] 香港 02");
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
}
