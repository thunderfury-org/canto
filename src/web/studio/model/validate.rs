use serde_json::Value;

// Frontend mirror: web/src/data/templateDocument.js#validateTemplateContentLocal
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
    let defined_rule_set_tags = validate_rule_sets(obj, &outbound_targets)?;
    let dns_server_tags = validate_dns(obj, &outbound_targets, &defined_rule_set_tags)?;
    super::validate_refs::validate_experimental(obj, &outbound_targets)?;
    super::validate_refs::validate_endpoints_refs(obj, &outbound_targets, &dns_server_tags)?;
    super::validate_refs::validate_ntp_refs(obj, &outbound_targets, &dns_server_tags)?;
    super::validate_refs::validate_services_refs(obj, &outbound_targets, &dns_server_tags)?;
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
            super::validate_refs::validate_route_preferred_by(rule_obj, outbound_targets)?;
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
        if rule_obj.get("rule_set").is_some() || rule_obj.get("preferred_by").is_some() {
            let mut proxy = serde_json::Map::new();
            if let Some(target_rs) = rule_obj.get("rule_set") {
                proxy.insert("rule_set".to_string(), target_rs.clone());
            }
            if let Some(preferred_by) = rule_obj.get("preferred_by") {
                proxy.insert("preferred_by".to_string(), preferred_by.clone());
            }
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

pub(super) fn extract_domain_resolver_tag(
    val: &Value,
    scope: &str,
) -> std::result::Result<String, String> {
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

#[cfg(test)]
mod tests {
    use super::super::time::is_safe_id;
    use super::*;

    #[test]
    fn test_validates_template_content_shape() {
        use serde_json::json;

        assert!(validate_template_content(&json!([])).is_err());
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
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "outbounds": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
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
        assert!(
            validate_template_content(&json!({
                "policy_groups": [{ "type": "direct", "tag": "直连" }],
                "route": { "rule_set": [{ "type": "remote", "tag": "cn", "url": "https://example.com/cn.srs" }] }
            }))
            .is_err()
        );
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
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "direct-out" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["直连"] }
                ]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["直连"], "default": "missing" }
                ]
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
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": [1] }
                ]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["{(?i)hk}"] }
                ]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "policy_groups": [
                    { "type": "direct", "tag": "直连" },
                    { "type": "selector", "tag": "默认策略", "outbounds": ["unknown_group"] }
                ]
            }))
            .is_err()
        );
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
        assert!(
            validate_template_content(&json!({
                "endpoints": [{ "type": "tailscale", "tag": "ts-ep" }],
                "node_groups": [{ "type": "urltest", "tag": "ts-ep", "outbounds": ["{.*}"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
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
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "urltest", "tag": "hk", "outbounds": ["hk-01"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "urltest", "tag": "hk", "outbounds": ["{[}"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
        assert!(
            validate_template_content(&json!({
                "node_groups": [{ "type": "urltest", "tag": "hk", "outbounds": ["{}"] }],
                "policy_groups": [{ "type": "direct", "tag": "直连" }]
            }))
            .is_err()
        );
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
}
