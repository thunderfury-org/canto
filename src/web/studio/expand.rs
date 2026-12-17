use std::collections::{BTreeMap, HashMap, HashSet};

use regex::RegexBuilder;
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct Expansion {
    pub config: Value,
    pub matched_map: BTreeMap<String, Vec<String>>,
    pub total_nodes: usize,
    pub used_count: usize,
}

pub fn expand_profile(template_content: &Value, nodes: &[Value]) -> Expansion {
    let policy_groups = template_content
        .get("policy_groups")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let node_groups = template_content
        .get("node_groups")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let endpoints = template_content
        .get("endpoints")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut reserved_tags: HashSet<String> = HashSet::new();
    for item in policy_groups
        .iter()
        .chain(node_groups.iter())
        .chain(endpoints.iter())
    {
        if let Some(tag) = node_tag(item) {
            reserved_tags.insert(tag.to_string());
        }
    }

    let mut nodes_by_tag: HashMap<String, Value> = HashMap::new();
    let mut tag_order: Vec<String> = Vec::new();
    let mut seen_counts: HashMap<String, usize> = HashMap::new();
    let mut used_tags = reserved_tags.clone();

    for node in nodes {
        let Some(base_tag) = node_tag(node).map(str::to_string) else {
            continue;
        };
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
            obj.insert("tag".to_string(), Value::String(final_tag.clone()));
        }
        nodes_by_tag.insert(final_tag.clone(), node_clone);
        tag_order.push(final_tag);
    }
    let total_nodes = tag_order.len();

    let fallback_tag = policy_groups.iter().find_map(|outbound| {
        if outbound.get("type").and_then(Value::as_str) == Some("direct") {
            node_tag(outbound).map(str::to_string)
        } else {
            None
        }
    });

    let mut matched_map = BTreeMap::new();
    let mut regex_hits: HashSet<String> = HashSet::new();
    let mut referenced_tags: HashSet<String> = HashSet::new();
    let mut expanded_node_groups: Vec<Value> = Vec::with_capacity(node_groups.len());

    for mut group in node_groups {
        let group_tag = node_tag(&group).unwrap_or("").to_string();
        let targets: Vec<String> = group
            .get("outbounds")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let mut new_targets: Vec<String> = Vec::new();
        let mut group_hits: Vec<String> = Vec::new();
        let mut seen_in_group: HashSet<String> = HashSet::new();

        for target in targets {
            if let Some(pattern) = placeholder_pattern(&target) {
                let mut hits = match_tags(pattern, &tag_order);
                hits.sort();
                hits.dedup();
                for tag in hits {
                    regex_hits.insert(tag.clone());
                    if seen_in_group.insert(tag.clone()) {
                        group_hits.push(tag.clone());
                        new_targets.push(tag);
                    }
                }
            }
        }

        if new_targets.is_empty()
            && let Some(tag) = fallback_tag.clone()
        {
            new_targets.push(tag);
        }

        for tag in &new_targets {
            if nodes_by_tag.contains_key(tag) {
                referenced_tags.insert(tag.clone());
            }
        }

        group_hits.sort();
        matched_map.insert(group_tag, group_hits);
        if let Some(obj) = group.as_object_mut() {
            obj.insert(
                "outbounds".to_string(),
                Value::Array(new_targets.into_iter().map(Value::String).collect()),
            );
        }
        expanded_node_groups.push(group);
    }

    let (terminal_policies, selector_policies): (Vec<Value>, Vec<Value>) = policy_groups
        .into_iter()
        .partition(|outbound| outbound.get("type").and_then(Value::as_str) == Some("direct"));

    let mut assembled_outbounds: Vec<Value> = Vec::new();
    assembled_outbounds.extend(selector_policies);
    assembled_outbounds.extend(expanded_node_groups);
    assembled_outbounds.extend(terminal_policies);

    let mut existing_tags: HashSet<String> = reserved_tags;
    for outbound in &assembled_outbounds {
        if let Some(tag) = node_tag(outbound) {
            existing_tags.insert(tag.to_string());
        }
    }

    let mut to_append: Vec<String> = referenced_tags.into_iter().collect();
    to_append.sort();
    for tag in to_append {
        if existing_tags.contains(&tag) {
            continue;
        }
        if let Some(node) = nodes_by_tag.get(&tag) {
            assembled_outbounds.push(node.clone());
            existing_tags.insert(tag);
        }
    }

    let mut config = template_content.clone();
    if let Some(obj) = config.as_object_mut() {
        obj.remove("policy_groups");
        obj.remove("node_groups");
        obj.insert("outbounds".to_string(), Value::Array(assembled_outbounds));

        if let Some(dns_obj) = obj.get_mut("dns").and_then(Value::as_object_mut) {
            if let Some(servers) = dns_obj.get_mut("servers").and_then(Value::as_array_mut) {
                for server in servers {
                    let Some(server_obj) = server.as_object_mut() else {
                        continue;
                    };
                    if server_obj
                        .get("detour")
                        .is_some_and(|v| v.is_null() || v.as_str() == Some(""))
                    {
                        server_obj.remove("detour");
                    }
                    let is_non_address_type = server_obj
                        .get("type")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .is_some_and(|t| {
                            matches!(
                                t,
                                "local" | "hosts" | "dhcp" | "fakeip" | "tailscale" | "resolved"
                            )
                        });
                    if is_non_address_type {
                        server_obj.remove("server");
                        server_obj.remove("server_port");
                    }
                }
            }
            if let Some(rules) = dns_obj.get_mut("rules").and_then(Value::as_array_mut) {
                strip_empty_dns_rule_servers(rules);
            }
        }

        if let Some(mut rule_sets_val) = obj.remove("rule_sets") {
            let mut has_rule_sets = false;
            if let Some(rule_sets_arr) = rule_sets_val.as_array_mut() {
                rule_sets_arr.retain(|rs| {
                    if let Some(arr) = rs.get("tag").and_then(Value::as_array) {
                        !arr.is_empty()
                    } else if let Some(s) = rs.get("tag").and_then(Value::as_str) {
                        !s.trim().is_empty()
                    } else {
                        false
                    }
                });
                has_rule_sets = !rule_sets_arr.is_empty();
                let mut clients = Vec::new();
                let mut client_tags: HashMap<String, String> = HashMap::new();
                for rs in rule_sets_arr.iter_mut() {
                    let Some(rs_obj) = rs.as_object_mut() else {
                        continue;
                    };
                    rs_obj.remove("name");
                    rs_obj.remove("source_url");
                    rs_obj.remove("tag_prefix");
                    rs_obj.remove("category");
                    rs_obj.remove("preset_id");
                    if rs_obj
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("remote")
                        != "remote"
                    {
                        rs_obj.remove("update_interval");
                    }
                    let detour = rs_obj
                        .remove("http_client")
                        .as_ref()
                        .and_then(|client| client.get("detour"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|detour| !detour.is_empty())
                        .map(str::to_string);
                    if let Some(detour) = detour {
                        let client_tag = client_tags.entry(detour.clone()).or_insert_with(|| {
                            let tag = format!("http-{detour}");
                            clients.push(json!({ "tag": tag, "detour": detour }));
                            tag
                        });
                        rs_obj.insert("http_client".to_string(), Value::String(client_tag.clone()));
                    }
                }
                if !clients.is_empty() {
                    let default_http_client = clients[0]["tag"].clone();
                    obj.insert("http_clients".to_string(), Value::Array(clients));
                    let route_entry = obj
                        .entry("route".to_string())
                        .or_insert_with(|| Value::Object(serde_json::Map::new()));
                    if let Some(route_obj) = route_entry.as_object_mut() {
                        route_obj.insert("default_http_client".to_string(), default_http_client);
                    }
                }
            }
            if has_rule_sets {
                let route_entry = obj
                    .entry("route".to_string())
                    .or_insert_with(|| Value::Object(serde_json::Map::new()));
                if let Some(route_obj) = route_entry.as_object_mut() {
                    route_obj.insert("rule_set".to_string(), rule_sets_val);
                }
            }
        }
    }

    Expansion {
        config,
        matched_map,
        total_nodes,
        used_count: regex_hits.len(),
    }
}

fn strip_empty_dns_rule_servers(rules: &mut [Value]) {
    for rule in rules {
        let Some(rule_obj) = rule.as_object_mut() else {
            continue;
        };
        if rule_obj
            .get("server")
            .is_some_and(|v| v.is_null() || v.as_str() == Some(""))
        {
            rule_obj.remove("server");
        }
        if let Some(sub_rules) = rule_obj.get_mut("rules").and_then(Value::as_array_mut) {
            strip_empty_dns_rule_servers(sub_rules);
        }
    }
}

fn node_tag(node: &Value) -> Option<&str> {
    node.get("tag")
        .and_then(Value::as_str)
        .filter(|tag| !tag.is_empty())
}

fn placeholder_pattern(target: &str) -> Option<&str> {
    let trimmed = target.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('{') && trimmed.ends_with('}') {
        Some(trimmed[1..trimmed.len() - 1].trim())
    } else {
        None
    }
}

fn match_tags(pattern: &str, tags: &[String]) -> Vec<String> {
    if pattern.is_empty() {
        return Vec::new();
    }
    let Ok(re) = RegexBuilder::new(pattern).case_insensitive(true).build() else {
        return Vec::new();
    };
    tags.iter()
        .filter(|tag| re.is_match(tag))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vless(tag: &str) -> Value {
        json!({ "type": "vless", "tag": tag, "server": "example.com", "server_port": 443 })
    }

    fn tags_of(group: &Value) -> Vec<String> {
        group["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect()
    }

    fn outbound_tags(config: &Value) -> Vec<String> {
        config["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["tag"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn test_expands_case_insensitive_region_placeholder() {
        let template = json!({
            "node_groups": [
                { "type": "urltest", "tag": "香港节点", "outbounds": [" { (?i)(港|hk) } "] }
            ],
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ]
        });
        let nodes = vec![vless("JP-01"), vless("HK-01"), vless("港-02")];
        let expansion = expand_profile(&template, &nodes);

        assert_eq!(
            tags_of(&expansion.config["outbounds"][0]),
            vec!["HK-01", "港-02"]
        );
        assert_eq!(
            expansion.matched_map.get("香港节点").unwrap(),
            &vec!["HK-01".to_string(), "港-02".to_string()]
        );
        assert_eq!(expansion.total_nodes, 3);
        assert_eq!(expansion.used_count, 2);
        assert_eq!(
            outbound_tags(&expansion.config),
            vec!["香港节点", "直连", "HK-01", "港-02"]
        );
        assert_eq!(expansion.config["outbounds"][2]["type"], "vless");
        assert_eq!(expansion.config["outbounds"][2]["server"], "example.com");
        assert!(
            expansion.config["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .all(|o| o["tag"].as_str().unwrap() != "JP-01")
        );
    }

    #[test]
    fn test_expands_wildcard_and_prefix_placeholders() {
        let template = json!({
            "node_groups": [
                { "type": "selector", "tag": "My 节点", "outbounds": ["{My-}"] },
                { "type": "urltest", "tag": "ALL", "outbounds": ["{.*}"] }
            ],
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ]
        });
        let nodes = vec![vless("World-US-01"), vless("My-VPS"), vless("HK-01")];
        let expansion = expand_profile(&template, &nodes);

        assert_eq!(tags_of(&expansion.config["outbounds"][0]), vec!["My-VPS"]);
        assert_eq!(
            tags_of(&expansion.config["outbounds"][1]),
            vec!["HK-01", "My-VPS", "World-US-01"]
        );
        assert_eq!(expansion.used_count, 3);
    }

    #[test]
    fn test_falls_back_to_existing_direct_tag_when_regex_matches_nothing() {
        let template = json!({
            "node_groups": [
                { "type": "selector", "tag": "香港节点", "outbounds": ["{(?i)hk}"] }
            ],
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ]
        });
        let expansion = expand_profile(&template, &[vless("JP-01")]);
        assert_eq!(tags_of(&expansion.config["outbounds"][0]), vec!["直连"]);
        assert_eq!(expansion.used_count, 0);
        assert_eq!(
            expansion.matched_map.get("香港节点").unwrap(),
            &Vec::<String>::new()
        );
    }

    #[test]
    fn test_invalid_regex_is_treated_as_zero_matches() {
        let template = json!({
            "node_groups": [
                { "type": "urltest", "tag": "g", "outbounds": ["{[}"] }
            ],
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ]
        });
        let expansion = expand_profile(&template, &[vless("HK-01")]);
        assert_eq!(tags_of(&expansion.config["outbounds"][0]), vec!["直连"]);
        assert_eq!(expansion.used_count, 0);
    }

    #[test]
    fn test_disambiguates_node_colliding_with_group_tag() {
        let template = json!({
            "node_groups": [
                { "type": "selector", "tag": "HK-01", "outbounds": ["{(?i)hk}"] }
            ],
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ]
        });
        let expansion = expand_profile(&template, &[vless("HK-01")]);
        assert_eq!(tags_of(&expansion.config["outbounds"][0]), vec!["HK-01-2"]);
        assert_eq!(
            outbound_tags(&expansion.config),
            vec!["HK-01", "直连", "HK-01-2"]
        );
        assert_eq!(expansion.config["outbounds"][0]["type"], "selector");
        assert_eq!(expansion.config["outbounds"][2]["type"], "vless");
    }

    #[test]
    fn test_disambiguates_duplicate_node_tags_across_sources() {
        let template = json!({
            "node_groups": [
                { "type": "urltest", "tag": "ALL", "outbounds": ["{.*}"] }
            ],
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ]
        });
        let first = json!({ "type": "vless", "tag": "HK-01", "server": "first.example" });
        let second = json!({ "type": "trojan", "tag": "HK-01", "server": "second.example" });
        let expansion = expand_profile(&template, &[first, second]);
        let appended_first = expansion.config["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "HK-01")
            .unwrap();
        let appended_second = expansion.config["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "HK-01-2")
            .unwrap();
        assert_eq!(appended_first["type"], "vless");
        assert_eq!(appended_first["server"], "first.example");
        assert_eq!(appended_second["type"], "trojan");
        assert_eq!(appended_second["server"], "second.example");
        assert_eq!(expansion.total_nodes, 2);
        assert_eq!(expansion.used_count, 2);
    }

    #[test]
    fn test_expands_rule_sets_into_route_rule_set() {
        let template = json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "node_groups": [{ "type": "urltest", "tag": "ALL", "outbounds": ["{.*}"] }],
            "rule_sets": [
                {
                    "type": "remote",
                    "tag": ["cn", "ai", "netflix"],
                    "format": "binary",
                    "url": "https://github.com/DustinWin/ruleset_geodata/releases/download/sing-box-ruleset/{tag}.srs",
                    "http_client": { "detour": "ALL" }
                }
            ],
            "route": {
                "rules": [
                    { "rule_set": ["cn"], "outbound": "直连" }
                ]
            }
        });
        let expansion = expand_profile(&template, &[]);
        assert!(expansion.config.get("rule_sets").is_none());
        assert_eq!(
            expansion.config["route"]["rule_set"][0]["tag"],
            json!(["cn", "ai", "netflix"])
        );
        assert_eq!(expansion.config["route"]["rule_set"][0]["format"], "binary");
    }

    #[test]
    fn test_compiles_rule_source_detours_into_http_clients() {
        let template = json!({
            "policy_groups": [{ "type": "direct", "tag": "直连" }],
            "node_groups": [{ "type": "urltest", "tag": "ALL", "outbounds": ["{.*}"] }],
            "rule_sets": [
                {
                    "type": "remote",
                    "tag": ["cn"],
                    "format": "binary",
                    "url": "https://example.com/{tag}.srs",
                    "http_client": { "detour": "ALL" },
                    "name": "域名"
                },
                {
                    "type": "remote",
                    "tag": ["cnip"],
                    "format": "binary",
                    "url": "https://example.com/{tag}.srs",
                    "http_client": { "detour": "直连" }
                },
                {
                    "type": "remote",
                    "tag": ["ai"],
                    "format": "binary",
                    "url": "https://example.com/{tag}.srs",
                    "http_client": { "detour": "ALL" }
                }
            ]
        });

        let expansion = expand_profile(&template, &[]);

        assert_eq!(
            expansion.config["http_clients"],
            json!([
                { "tag": "http-ALL", "detour": "ALL" },
                { "tag": "http-直连", "detour": "直连" }
            ])
        );
        assert_eq!(expansion.config["route"]["default_http_client"], "http-ALL");
        assert_eq!(
            expansion.config["route"]["rule_set"][0]["http_client"],
            "http-ALL"
        );
        assert_eq!(
            expansion.config["route"]["rule_set"][1]["http_client"],
            "http-直连"
        );
        assert_eq!(
            expansion.config["route"]["rule_set"][2]["http_client"],
            "http-ALL"
        );
        assert!(
            expansion.config["route"]["rule_set"][0]
                .get("name")
                .is_none()
        );
    }

    #[test]
    fn test_omits_http_clients_without_rule_sources() {
        let template = json!({
            "policy_groups": [
                { "type": "direct", "tag": "直连" },
                { "type": "selector", "tag": "默认策略", "outbounds": ["直连"] }
            ],
            "dns": { "strategy": "ipv4_only" }
        });

        let expansion = expand_profile(&template, &[]);

        assert!(expansion.config.get("http_clients").is_none());
        assert!(expansion.config.get("route").is_none());
        assert_eq!(outbound_tags(&expansion.config), vec!["默认策略", "直连"]);
    }

    #[test]
    fn test_expands_with_direct_in_policy_groups() {
        let template = json!({
            "node_groups": [
                { "type": "urltest", "tag": "香港节点", "outbounds": ["{(?i)(港|hk)}"] }
            ],
            "policy_groups": [
                { "type": "direct", "tag": "直连" },
                { "type": "selector", "tag": "默认策略", "outbounds": ["香港节点", "直连"] }
            ]
        });
        let nodes = vec![vless("HK-01")];
        let expansion = expand_profile(&template, &nodes);

        assert_eq!(
            outbound_tags(&expansion.config),
            vec!["默认策略", "香港节点", "直连", "HK-01"]
        );
        assert_eq!(expansion.config["outbounds"][0]["type"], "selector");
        assert_eq!(expansion.config["outbounds"][1]["type"], "urltest");
        assert_eq!(expansion.config["outbounds"][2]["type"], "direct");
    }

    #[test]
    fn test_strips_empty_dns_server_detour() {
        let template = json!({
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ],
            "dns": {
                "servers": [
                    {
                        "tag": "dns_direct",
                        "type": "https",
                        "server": "doh.pub",
                        "domain_resolver": "dns_resolver",
                        "detour": ""
                    },
                    {
                        "tag": "dns_resolver",
                        "type": "udp",
                        "server": "223.5.5.5",
                        "detour": null
                    },
                    {
                        "tag": "dns_kept",
                        "type": "https",
                        "server": "1.1.1.1",
                        "detour": "直连"
                    }
                ]
            }
        });
        let expansion = expand_profile(&template, &[]);
        let servers = expansion.config["dns"]["servers"].as_array().unwrap();
        assert!(servers[0].get("detour").is_none());
        assert!(servers[1].get("detour").is_none());
        assert_eq!(servers[2]["detour"], "直连");
    }

    #[test]
    fn test_strips_empty_dns_rule_server() {
        let template = json!({
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ],
            "dns": {
                "servers": [
                    { "tag": "dns_direct", "type": "udp", "server": "223.5.5.5" }
                ],
                "rules": [
                    {
                        "domain_keyword": ["_dns-sd._udp"],
                        "action": "predefined",
                        "rcode": "NXDOMAIN",
                        "server": ""
                    },
                    {
                        "type": "logical",
                        "mode": "and",
                        "rules": [
                            { "domain": ["ads.example"], "server": null }
                        ],
                        "action": "reject",
                        "server": ""
                    },
                    {
                        "domain_suffix": ["example.com"],
                        "server": "dns_direct"
                    }
                ]
            }
        });
        let expansion = expand_profile(&template, &[]);
        let rules = expansion.config["dns"]["rules"].as_array().unwrap();
        assert!(rules[0].get("server").is_none());
        assert!(rules[1].get("server").is_none());
        assert!(rules[1]["rules"][0].get("server").is_none());
        assert_eq!(rules[2]["server"], "dns_direct");
    }

    #[test]
    fn test_strips_server_address_on_non_address_dns_servers() {
        let template = json!({
            "policy_groups": [
                { "type": "direct", "tag": "直连" }
            ],
            "dns": {
                "servers": [
                    { "tag": "dns_fakeip", "type": "fakeip", "server": "1.1.1.1", "server_port": 53, "inet4_range": "198.18.0.0/15" },
                    { "tag": "dns_local", "type": "local", "server": "1.1.1.1" },
                    { "tag": "dns_proxy", "type": "https", "server": "1.1.1.1" }
                ]
            }
        });
        let expansion = expand_profile(&template, &[]);
        let servers = expansion.config["dns"]["servers"].as_array().unwrap();
        assert!(servers[0].get("server").is_none());
        assert!(servers[0].get("server_port").is_none());
        assert_eq!(servers[0]["inet4_range"], "198.18.0.0/15");
        assert!(servers[1].get("server").is_none());
        assert_eq!(servers[2]["server"], "1.1.1.1");
    }
}
