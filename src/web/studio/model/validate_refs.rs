//! sing-box 1.14 module and rule reference validation helpers.
//! Frontend mirror: `web/src/data/templateDocument.js#validateTemplateContentLocal`.
//! Design boundary: `route.rules[].inbound` / `dns.rules[].inbound` deliberately does not assert
//! existence against `inbounds`, because derived templates (e.g. OpenWrt with `modules.inbounds = []`)
//! inherit base rules referencing base inbounds.

use std::collections::HashSet;

use serde_json::{Map, Value};

use super::validate::extract_domain_resolver_tag;

pub(super) fn validate_experimental(
    obj: &Map<String, Value>,
    outbound_targets: &HashSet<String>,
) -> std::result::Result<(), String> {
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
    if let Some(clash_api) = exp.get("clash_api").and_then(Value::as_object)
        && let Some(detour_val) = clash_api.get("external_ui_download_detour")
        && !detour_val.is_null()
    {
        let Some(detour) = detour_val.as_str() else {
            return Err(
                "experimental.clash_api.external_ui_download_detour must be a string".to_string(),
            );
        };
        if !detour.is_empty() && !outbound_targets.contains(detour) {
            return Err(format!(
                "experimental.clash_api.external_ui_download_detour references undefined outbound '{detour}'"
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_endpoints_refs(
    obj: &Map<String, Value>,
    outbound_targets: &HashSet<String>,
    dns_server_tags: &HashSet<String>,
) -> std::result::Result<(), String> {
    let Some(endpoints) = obj.get("endpoints").and_then(Value::as_array) else {
        return Ok(());
    };
    for endpoint in endpoints {
        let Some(item) = endpoint.as_object() else {
            continue;
        };
        let tag = item
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        validate_optional_detour(
            item,
            &format!("endpoint '{tag}'"),
            outbound_targets,
            Some(tag),
        )?;
        validate_optional_domain_resolver(item, &format!("endpoint '{tag}'"), dns_server_tags)?;
    }
    Ok(())
}

pub(super) fn validate_ntp_refs(
    obj: &Map<String, Value>,
    outbound_targets: &HashSet<String>,
    dns_server_tags: &HashSet<String>,
) -> std::result::Result<(), String> {
    let Some(ntp) = obj.get("ntp").and_then(Value::as_object) else {
        return Ok(());
    };
    validate_optional_detour(ntp, "ntp", outbound_targets, None)?;
    validate_optional_domain_resolver(ntp, "ntp", dns_server_tags)?;
    Ok(())
}

pub(super) fn validate_services_refs(
    obj: &Map<String, Value>,
    outbound_targets: &HashSet<String>,
    dns_server_tags: &HashSet<String>,
) -> std::result::Result<(), String> {
    let Some(services) = obj.get("services").and_then(Value::as_array) else {
        return Ok(());
    };
    for (idx, service) in services.iter().enumerate() {
        let Some(item) = service.as_object() else {
            continue;
        };
        let label = item
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|tag| format!("service '{tag}'"))
            .unwrap_or_else(|| format!("services[{idx}]"));
        validate_optional_detour(item, &label, outbound_targets, None)?;
        validate_optional_domain_resolver(item, &label, dns_server_tags)?;
    }
    Ok(())
}

pub(super) fn validate_route_preferred_by(
    rule_obj: &Map<String, Value>,
    outbound_targets: &HashSet<String>,
) -> std::result::Result<(), String> {
    let Some(val) = rule_obj.get("preferred_by") else {
        return Ok(());
    };
    if val.is_null() {
        return Ok(());
    }
    if let Some(tag) = val.as_str() {
        if !tag.is_empty() && !outbound_targets.contains(tag) {
            return Err(format!(
                "route rule preferred_by references undefined outbound '{tag}'"
            ));
        }
        return Ok(());
    }
    if let Some(arr) = val.as_array() {
        for item in arr {
            let Some(tag) = item.as_str() else {
                return Err("route rule preferred_by array elements must be strings".to_string());
            };
            if !tag.is_empty() && !outbound_targets.contains(tag) {
                return Err(format!(
                    "route rule preferred_by references undefined outbound '{tag}'"
                ));
            }
        }
        return Ok(());
    }
    Err("route rule preferred_by must be a string or array of strings".to_string())
}

fn validate_optional_detour(
    item: &Map<String, Value>,
    scope: &str,
    outbound_targets: &HashSet<String>,
    self_tag: Option<&str>,
) -> std::result::Result<(), String> {
    let Some(detour_val) = item.get("detour") else {
        return Ok(());
    };
    if detour_val.is_null() {
        return Ok(());
    }
    let Some(detour) = detour_val.as_str() else {
        return Err(format!("{scope} detour must be a string"));
    };
    if detour.is_empty() {
        return Ok(());
    }
    if self_tag.is_some_and(|tag| !tag.is_empty() && tag == detour) {
        return Err(format!("{scope} detour cannot reference itself"));
    }
    if !outbound_targets.contains(detour) {
        return Err(format!(
            "{scope} detour references undefined outbound '{detour}'"
        ));
    }
    Ok(())
}

fn validate_optional_domain_resolver(
    item: &Map<String, Value>,
    scope: &str,
    dns_server_tags: &HashSet<String>,
) -> std::result::Result<(), String> {
    let Some(resolver_val) = item.get("domain_resolver") else {
        return Ok(());
    };
    if resolver_val.is_null() {
        return Ok(());
    }
    let resolver_tag = extract_domain_resolver_tag(resolver_val, scope)?;
    if !dns_server_tags.contains(&resolver_tag) {
        return Err(format!(
            "{scope} domain_resolver references undefined dns server '{resolver_tag}'"
        ));
    }
    Ok(())
}
