use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::web::studio::model::{
    Profile, Template, TemplateOverlay, is_safe_id, normalize_template_overlay,
    synthesize_template_content, validate_template_content, validate_template_overlay,
};
use crate::web::studio::store::TemplateMutationError;

#[derive(Debug, Clone)]
pub struct DerivedTemplateUpdate {
    pub id: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub overlay: TemplateOverlay,
    pub base_updated_at: Option<String>,
    pub force: bool,
}

pub fn prepare_base_dependents_update(
    templates: &[Template],
    base_id: &str,
    next_base_content: &Value,
    derived_updates: Option<&[DerivedTemplateUpdate]>,
    next_stamp: fn(Option<&str>) -> String,
) -> std::result::Result<Vec<(usize, Template)>, TemplateMutationError> {
    let mut updates_by_id: HashMap<&str, &DerivedTemplateUpdate> = HashMap::new();
    let mut seen_ids: HashSet<&str> = HashSet::new();

    for upd in derived_updates.unwrap_or(&[]) {
        if !is_safe_id(&upd.id) {
            return Err(TemplateMutationError::InvalidInput(format!(
                "invalid derived template id '{}'",
                upd.id
            )));
        }
        if !seen_ids.insert(upd.id.as_str()) {
            return Err(TemplateMutationError::InvalidInput(format!(
                "duplicate derived template update '{}'",
                upd.id
            )));
        }
        let Some(existing_child) = templates.iter().find(|item| item.id == upd.id) else {
            return Err(TemplateMutationError::NotFound(format!(
                "derived template '{}' not found",
                upd.id
            )));
        };
        if existing_child.base_template_id.as_deref() != Some(base_id) {
            return Err(TemplateMutationError::InvalidInput(format!(
                "template '{}' is not derived from '{}'",
                upd.id, base_id
            )));
        }
        if !upd.force
            && let Some(base_ts) = upd.base_updated_at.as_deref()
            && existing_child.updated_at.as_deref() != Some(base_ts)
        {
            return Err(TemplateMutationError::Conflict(format!(
                "derived template \"{}\" was updated since it was loaded",
                existing_child.name
            )));
        }
        if upd.name.as_deref().is_some_and(|n| n.trim().is_empty()) {
            return Err(TemplateMutationError::InvalidInput(format!(
                "derived template '{}' name cannot be empty",
                upd.id
            )));
        }
        updates_by_id.insert(upd.id.as_str(), upd);
    }

    let mut updated_children = Vec::new();
    let mut validation_failures = Vec::new();

    for (idx, existing_child) in templates.iter().enumerate() {
        if existing_child.base_template_id.as_deref() != Some(base_id) {
            continue;
        }
        if let Some(upd) = updates_by_id.remove(existing_child.id.as_str()) {
            let child_name = upd
                .name
                .as_deref()
                .map(|n| n.trim().to_string())
                .unwrap_or_else(|| existing_child.name.clone());
            let child_desc = upd
                .description
                .as_deref()
                .map(|d| d.trim().to_string())
                .unwrap_or_else(|| existing_child.description.clone());
            let next_overlay = normalize_template_overlay(upd.overlay.clone());
            if let Err(err) = validate_template_overlay(&next_overlay) {
                return Err(TemplateMutationError::InvalidInput(format!(
                    "derived template \"{child_name}\" invalid overlay: {err}"
                )));
            }
            let synthesized = synthesize_template_content(next_base_content, &next_overlay);
            if let Err(err) = validate_template_content(&synthesized) {
                validation_failures.push(format!("derived template \"{child_name}\": {err}"));
            } else {
                updated_children.push((
                    idx,
                    Template {
                        id: existing_child.id.clone(),
                        name: child_name,
                        description: child_desc,
                        updated_at: Some(next_stamp(existing_child.updated_at.as_deref())),
                        base_template_id: Some(base_id.to_string()),
                        overlay: Some(next_overlay),
                        content: synthesized,
                    },
                ));
            }
        } else {
            let overlay = existing_child.overlay.clone().unwrap_or_default();
            let synthesized = synthesize_template_content(next_base_content, &overlay);
            if let Err(err) = validate_template_content(&synthesized) {
                validation_failures.push(format!(
                    "derived template \"{}\": {err}",
                    existing_child.name
                ));
            }
        }
    }

    if !validation_failures.is_empty() {
        return Err(TemplateMutationError::InvalidInput(format!(
            "cannot save base template: {}",
            validation_failures.join("; ")
        )));
    }

    Ok(updated_children)
}

pub fn build_delete_template_conflict_message(
    derived: &[Template],
    profiles: &[Profile],
) -> Option<String> {
    let mut parts = Vec::new();
    if !derived.is_empty() {
        let names: Vec<String> = derived.iter().map(|t| format!("\"{}\"", t.name)).collect();
        parts.push(format!(
            "inherited by derived template(s): {}",
            names.join(", ")
        ));
    }
    if !profiles.is_empty() {
        let names: Vec<String> = profiles.iter().map(|p| format!("\"{}\"", p.name)).collect();
        parts.push(format!(
            "currently in use by profile(s): {}",
            names.join(", ")
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("cannot delete template: {}", parts.join("; ")))
    }
}
