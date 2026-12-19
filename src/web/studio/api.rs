use crate::web::state::WebState;
use crate::web::studio::compiler::CompileError;
use crate::web::studio::manager::is_http_url;
use crate::web::studio::model::{
    NodeSource, Profile, RenameRule, SourceKind, TemplateOverlay, new_profile_id, new_source_id,
    new_template_id, normalize_custom_tags, normalize_pattern, normalize_prefix,
    normalize_protocols, normalize_rename_rules, now_rfc3339, synthesize_template_content,
    validate_filter_regex, validate_rename_regex, validate_single_layer_base,
    validate_template_content, validate_template_overlay,
};
use crate::web::studio::store::{TemplateDetachPatch, TemplateMutationError, TemplateUpdatePatch};
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSourceRequest {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: SourceKind,
    pub url: Option<String>,
    pub content: Option<String>,
    pub nodes: Option<Vec<Value>>,
    #[serde(default, alias = "exclude_protocols")]
    pub exclude_protocols: Vec<String>,
    #[serde(default, alias = "include_pattern")]
    pub include_pattern: Option<String>,
    #[serde(default, alias = "exclude_pattern")]
    pub exclude_pattern: Option<String>,
    #[serde(default, alias = "rename_rules")]
    pub rename_rules: Vec<RenameRule>,
    #[serde(default, alias = "prefix")]
    pub prefix: Option<String>,
    #[serde(default, alias = "custom_tags")]
    pub custom_tags: BTreeMap<String, String>,
    #[serde(default, alias = "refresh_interval_secs")]
    pub refresh_interval_secs: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSourceRequest {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<SourceKind>,
    pub url: Option<String>,
    pub content: Option<String>,
    pub nodes: Option<Vec<Value>>,
    #[serde(default, alias = "exclude_protocols")]
    pub exclude_protocols: Option<Vec<String>>,
    #[serde(default, alias = "include_pattern")]
    pub include_pattern: Option<String>,
    #[serde(default, alias = "exclude_pattern")]
    pub exclude_pattern: Option<String>,
    #[serde(default, alias = "rename_rules")]
    pub rename_rules: Option<Vec<RenameRule>>,
    #[serde(default, alias = "prefix")]
    pub prefix: Option<String>,
    #[serde(default, alias = "custom_tags")]
    pub custom_tags: Option<BTreeMap<String, String>>,
    #[serde(
        default,
        alias = "refresh_interval_secs",
        deserialize_with = "deserialize_optional_nullable"
    )]
    pub refresh_interval_secs: Option<Option<u64>>,
}

fn deserialize_optional_nullable<'de, T, D>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

pub async fn list_sources(State(state): State<WebState>) -> Response {
    (StatusCode::OK, Json(state.sources.list().await)).into_response()
}

pub async fn get_source(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    match state.sources.get(&id).await {
        Some(source) => (StatusCode::OK, Json(source)).into_response(),
        None => json_error(StatusCode::NOT_FOUND, "source not found"),
    }
}

pub async fn create_source(
    State(state): State<WebState>,
    Json(req): Json<CreateSourceRequest>,
) -> Response {
    let name = req.name.trim();
    if name.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "name is required");
    }

    if let Some(inc) = req.include_pattern.as_deref()
        && let Err(err) = validate_filter_regex(inc)
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            &format!("invalid include regex: {err}"),
        );
    }
    if let Some(exc) = req.exclude_pattern.as_deref()
        && let Err(err) = validate_filter_regex(exc)
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            &format!("invalid exclude regex: {err}"),
        );
    }

    for rule in &req.rename_rules {
        if let Err(err) = validate_rename_regex(&rule.pattern) {
            return json_error(
                StatusCode::BAD_REQUEST,
                &format!("invalid rename regex: {err}"),
            );
        }
    }

    let refresh_interval_secs = match req.kind {
        SourceKind::Subscription => req.refresh_interval_secs,
        SourceKind::Manual => None,
    };
    let (url, content) = match req.kind {
        SourceKind::Subscription => (normalize_optional(req.url), None),
        SourceKind::Manual => (None, normalize_optional(req.content)),
    };
    let mut source = NodeSource {
        id: new_source_id(),
        name: name.to_string(),
        kind: req.kind,
        url,
        content,
        status: Default::default(),
        last_updated: None,
        last_error: None,
        node_count: 0,
        nodes: Vec::new(),
        exclude_protocols: normalize_protocols(req.exclude_protocols),
        include_pattern: normalize_pattern(req.include_pattern),
        exclude_pattern: normalize_pattern(req.exclude_pattern),
        rename_rules: normalize_rename_rules(req.rename_rules),
        prefix: normalize_prefix(req.prefix),
        custom_tags: normalize_custom_tags(req.custom_tags),
        refresh_interval_secs,
    };

    if source.kind == SourceKind::Subscription {
        let Some(url) = source.url.as_deref() else {
            return json_error(
                StatusCode::BAD_REQUEST,
                "subscription source requires a url",
            );
        };
        if !is_http_url(url) {
            return json_error(
                StatusCode::BAD_REQUEST,
                "subscription url must start with http:// or https://",
            );
        }
    }

    if let Some(nodes) = req.nodes.filter(|nodes| !nodes.is_empty()) {
        match validate_and_normalize_nodes(nodes) {
            Ok(valid) => source.mark_active(valid),
            Err(err) => return json_error(StatusCode::BAD_REQUEST, &err),
        }
    } else if let Err(err) = state.source_manager.ingest(&mut source).await {
        return json_error(StatusCode::BAD_REQUEST, &err);
    }

    match state.sources.insert(source).await {
        Ok(saved) => (StatusCode::CREATED, Json(saved)).into_response(),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn update_source(
    State(state): State<WebState>,
    Path(id): Path<String>,
    Json(req): Json<UpdateSourceRequest>,
) -> Response {
    let Some(mut source) = state.sources.get(&id).await else {
        return json_error(StatusCode::NOT_FOUND, "source not found");
    };

    if let Some(inc) = req.include_pattern.as_deref()
        && let Err(err) = validate_filter_regex(inc)
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            &format!("invalid include regex: {err}"),
        );
    }
    if let Some(exc) = req.exclude_pattern.as_deref()
        && let Err(err) = validate_filter_regex(exc)
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            &format!("invalid exclude regex: {err}"),
        );
    }

    if let Some(rules) = req.rename_rules.as_ref() {
        for rule in rules {
            if let Err(err) = validate_rename_regex(&rule.pattern) {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    &format!("invalid rename regex: {err}"),
                );
            }
        }
    }

    let prev_kind = source.kind.clone();
    let prev_url = normalize_optional(source.url.clone());
    let prev_content = normalize_optional(source.content.clone());

    if let Some(name) = req.name {
        let name = name.trim();
        if name.is_empty() {
            return json_error(StatusCode::BAD_REQUEST, "name is required");
        }
        source.name = name.to_string();
    }
    if let Some(kind) = req.kind {
        source.kind = kind;
    }
    if let Some(url) = req.url {
        source.url = normalize_optional(Some(url));
    }
    if let Some(content) = req.content {
        source.content = normalize_optional(Some(content));
    }
    if let Some(protocols) = req.exclude_protocols {
        source.exclude_protocols = normalize_protocols(protocols);
    }
    if let Some(pattern) = req.include_pattern {
        source.include_pattern = normalize_pattern(Some(pattern));
    }
    if let Some(pattern) = req.exclude_pattern {
        source.exclude_pattern = normalize_pattern(Some(pattern));
    }
    if let Some(rules) = req.rename_rules {
        source.rename_rules = normalize_rename_rules(rules);
    }
    if let Some(prefix) = req.prefix {
        source.prefix = normalize_prefix(Some(prefix));
    }
    if let Some(tags) = req.custom_tags {
        source.custom_tags = normalize_custom_tags(tags);
    }
    if let Some(refresh_interval) = req.refresh_interval_secs {
        source.refresh_interval_secs = refresh_interval;
    }
    match source.kind {
        SourceKind::Subscription => source.content = None,
        SourceKind::Manual => {
            source.url = None;
            source.refresh_interval_secs = None;
        }
    }

    if let Some(nodes) = req.nodes {
        match validate_and_normalize_nodes(nodes) {
            Ok(valid) => source.mark_active(valid),
            Err(err) => return json_error(StatusCode::BAD_REQUEST, &err),
        }
    } else {
        match source.kind {
            SourceKind::Subscription => {
                let Some(url) = source.url.as_deref() else {
                    return json_error(
                        StatusCode::BAD_REQUEST,
                        "subscription source requires a url",
                    );
                };
                if !is_http_url(url) {
                    return json_error(
                        StatusCode::BAD_REQUEST,
                        "subscription url must start with http:// or https://",
                    );
                }
                let should_fetch = prev_kind != SourceKind::Subscription || source.url != prev_url;
                if should_fetch {
                    state.source_manager.clear_cooldown(&source.id);
                    if let Err(err) = state.source_manager.ingest(&mut source).await {
                        return json_error(StatusCode::BAD_REQUEST, &err);
                    }
                }
            }
            SourceKind::Manual => {
                let should_parse =
                    prev_kind != SourceKind::Manual || source.content != prev_content;
                if should_parse {
                    if source.content.is_none() {
                        return json_error(
                            StatusCode::BAD_REQUEST,
                            "manual source requires content or nodes",
                        );
                    }
                    if let Err(err) = state.source_manager.ingest(&mut source).await {
                        return json_error(StatusCode::BAD_REQUEST, &err);
                    }
                } else if source.content.is_none() && source.nodes.is_empty() {
                    return json_error(
                        StatusCode::BAD_REQUEST,
                        "manual source requires content or nodes",
                    );
                }
            }
        }
    }

    match state.sources.replace(source).await {
        Ok(Some(saved)) => (StatusCode::OK, Json(saved)).into_response(),
        Ok(None) => json_error(StatusCode::NOT_FOUND, "source not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn delete_source(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let empty_risk = state.profiles.check_source_removal(&id).await;
    if !empty_risk.is_empty() {
        let names: Vec<String> = empty_risk
            .into_iter()
            .map(|p| format!("\"{}\"", p.name))
            .collect();
        return json_error(
            StatusCode::CONFLICT,
            &format!(
                "cannot delete source: would leave profile(s) with no sources: {}",
                names.join(", ")
            ),
        );
    }

    match state.sources.delete(&id).await {
        Ok(true) => {
            if let Err(err) = state.profiles.unbind_source(&id).await {
                return json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string());
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "source not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn refresh_source(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    match state.source_manager.refresh(&id).await {
        Ok(Some(saved)) => (StatusCode::OK, Json(saved)).into_response(),
        Ok(None) => json_error(StatusCode::NOT_FOUND, "source not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

fn normalize_optional(value: Option<String>) -> Option<String> {
    value.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTemplateRequest {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub base_template_id: Option<String>,
    #[serde(default)]
    pub overlay: Option<TemplateOverlay>,
    pub content: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTemplateRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub base_template_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub overlay: Option<Option<TemplateOverlay>>,
    pub content: Option<Value>,
    /// Baseline `updatedAt` the editor loaded. When set and different from the
    /// stored template, the update is rejected unless `force` is true.
    /// Omitted means replace unconditionally, for callers that predate drafts.
    pub base_updated_at: Option<String>,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachTemplateRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub overlay: Option<TemplateOverlay>,
    pub base_updated_at: Option<String>,
    #[serde(default)]
    pub force: bool,
}

fn template_mutation_error_response(err: TemplateMutationError) -> Response {
    match err {
        TemplateMutationError::InvalidInput(msg) => json_error(StatusCode::BAD_REQUEST, &msg),
        TemplateMutationError::NotFound(msg) => json_error(StatusCode::NOT_FOUND, &msg),
        TemplateMutationError::Conflict(msg) => json_error(StatusCode::CONFLICT, &msg),
        TemplateMutationError::Internal(err) => {
            json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string())
        }
    }
}

pub async fn list_templates(State(state): State<WebState>) -> Response {
    (StatusCode::OK, Json(state.templates.list().await)).into_response()
}

pub async fn get_template(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    match state.templates.get(&id).await {
        Some(template) => (StatusCode::OK, Json(template)).into_response(),
        None => json_error(StatusCode::NOT_FOUND, "template not found"),
    }
}

pub async fn create_template(
    State(state): State<WebState>,
    Json(req): Json<CreateTemplateRequest>,
) -> Response {
    let name = req.name.trim();
    if name.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "name is required");
    }

    match state
        .templates
        .create_checked(
            new_template_id(),
            name.to_string(),
            req.description.trim().to_string(),
            now_rfc3339(),
            req.base_template_id,
            req.overlay,
            req.content,
        )
        .await
    {
        Ok(saved) => (StatusCode::CREATED, Json(saved)).into_response(),
        Err(err) => template_mutation_error_response(err),
    }
}

pub async fn update_template(
    State(state): State<WebState>,
    Path(id): Path<String>,
    Json(req): Json<UpdateTemplateRequest>,
) -> Response {
    if let Some(name) = req.name.as_deref()
        && name.trim().is_empty()
    {
        return json_error(StatusCode::BAD_REQUEST, "name is required");
    }

    let patch = TemplateUpdatePatch {
        name: req.name.map(|n| n.trim().to_string()),
        description: req.description.map(|d| d.trim().to_string()),
        base_template_id: req.base_template_id,
        overlay: req.overlay,
        content: req.content,
    };

    match state
        .templates
        .update_checked(&id, patch, req.base_updated_at.as_deref(), req.force)
        .await
    {
        Ok(saved) => (StatusCode::OK, Json(saved)).into_response(),
        Err(err) => template_mutation_error_response(err),
    }
}

pub async fn detach_template(
    State(state): State<WebState>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let req: DetachTemplateRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
        DetachTemplateRequest::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(parsed) => parsed,
            Err(err) => {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    &format!("invalid detach request: {err}"),
                );
            }
        }
    };

    if let Some(name) = req.name.as_deref()
        && name.trim().is_empty()
    {
        return json_error(StatusCode::BAD_REQUEST, "name is required");
    }

    let patch = TemplateDetachPatch {
        name: req.name.map(|n| n.trim().to_string()),
        description: req.description.map(|d| d.trim().to_string()),
        overlay: req.overlay,
    };

    match state
        .templates
        .detach_checked(&id, patch, req.base_updated_at.as_deref(), req.force)
        .await
    {
        Ok(saved) => (StatusCode::OK, Json(saved)).into_response(),
        Err(err) => template_mutation_error_response(err),
    }
}

pub async fn delete_template(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let used_by = state.profiles.find_by_template(&id).await;
    if !used_by.is_empty() {
        let names: Vec<String> = used_by
            .into_iter()
            .map(|p| format!("\"{}\"", p.name))
            .collect();
        return json_error(
            StatusCode::CONFLICT,
            &format!(
                "cannot delete template: currently in use by profile(s): {}",
                names.join(", ")
            ),
        );
    }

    match state.templates.delete(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => json_error(StatusCode::NOT_FOUND, "template not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProfileRequest {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub template_id: String,
    pub source_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProfileRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub template_id: Option<String>,
    pub source_ids: Option<Vec<String>>,
    #[serde(default)]
    pub rotate_token: bool,
}

pub async fn list_profiles(State(state): State<WebState>) -> Response {
    let base = state.settings.resolve_public_url();
    let profiles: Vec<Profile> = state
        .profiles
        .list()
        .await
        .into_iter()
        .map(|profile| profile.with_public_url(&base))
        .collect();
    (StatusCode::OK, Json(profiles)).into_response()
}

pub async fn create_profile(
    State(state): State<WebState>,
    Json(req): Json<CreateProfileRequest>,
) -> Response {
    let name = req.name.trim();
    if name.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "name is required");
    }
    let source_ids = unique_ids(&req.source_ids);
    if let Err(err) = state
        .compiler
        .validate_refs(&req.template_id, &source_ids)
        .await
    {
        let (status, msg) = compile_error_response(err);
        return json_error(status, &msg);
    }

    let token = match state.compiler.allocate_unique_token().await {
        Ok(token) => token,
        Err(err) => {
            let (status, msg) = compile_error_response(err);
            return json_error(status, &msg);
        }
    };

    let profile = Profile {
        id: new_profile_id(),
        name: name.to_string(),
        description: req.description.trim().to_string(),
        template_id: req.template_id,
        source_ids,
        token,
        updated_at: Some(now_rfc3339()),
        public_url: None,
    };

    match state.profiles.insert(profile).await {
        Ok(saved) => (
            StatusCode::CREATED,
            Json(saved.with_public_url(&state.settings.resolve_public_url())),
        )
            .into_response(),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn update_profile(
    State(state): State<WebState>,
    Path(id): Path<String>,
    Json(req): Json<UpdateProfileRequest>,
) -> Response {
    let Some(mut profile) = state.profiles.get(&id).await else {
        return json_error(StatusCode::NOT_FOUND, "profile not found");
    };

    if let Some(name) = req.name {
        let name = name.trim();
        if name.is_empty() {
            return json_error(StatusCode::BAD_REQUEST, "name is required");
        }
        profile.name = name.to_string();
    }
    if let Some(description) = req.description {
        profile.description = description.trim().to_string();
    }
    if let Some(template_id) = req.template_id {
        profile.template_id = template_id;
    }
    if let Some(source_ids) = req.source_ids {
        profile.source_ids = unique_ids(&source_ids);
    }
    if let Err(err) = state
        .compiler
        .validate_refs(&profile.template_id, &profile.source_ids)
        .await
    {
        let (status, msg) = compile_error_response(err);
        return json_error(status, &msg);
    }
    if req.rotate_token {
        match state.compiler.allocate_unique_token().await {
            Ok(token) => profile.token = token,
            Err(err) => {
                let (status, msg) = compile_error_response(err);
                return json_error(status, &msg);
            }
        }
    }
    profile.updated_at = Some(now_rfc3339());

    match state.profiles.replace(profile).await {
        Ok(Some(saved)) => (
            StatusCode::OK,
            Json(saved.with_public_url(&state.settings.resolve_public_url())),
        )
            .into_response(),
        Ok(None) => json_error(StatusCode::NOT_FOUND, "profile not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn delete_profile(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    match state.profiles.delete(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => json_error(StatusCode::NOT_FOUND, "profile not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn get_profile(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    match state.profiles.get(&id).await {
        Some(profile) => (
            StatusCode::OK,
            Json(profile.with_public_url(&state.settings.resolve_public_url())),
        )
            .into_response(),
        None => json_error(StatusCode::NOT_FOUND, "profile not found"),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewTemplateRequest {
    pub content: Option<Value>,
    pub base_template_id: Option<String>,
    pub overlay: Option<TemplateOverlay>,
    #[serde(default)]
    pub source_ids: Vec<String>,
    #[serde(default)]
    pub check: bool,
}

pub async fn preview_template(
    State(state): State<WebState>,
    Path(id): Path<String>,
    Json(req): Json<PreviewTemplateRequest>,
) -> Response {
    let content = if let Some(overlay) = req.overlay {
        if let Err(err) = validate_template_overlay(&overlay) {
            return json_error(StatusCode::BAD_REQUEST, &err);
        }
        let base_id = if let Some(raw_base) = req.base_template_id {
            let trimmed = raw_base.trim().to_string();
            if trimmed.is_empty() {
                return json_error(StatusCode::BAD_REQUEST, "baseTemplateId cannot be empty");
            }
            trimmed
        } else {
            let Some(stored) = state.templates.get(&id).await else {
                return json_error(StatusCode::NOT_FOUND, "template not found");
            };
            let Some(stored_base) = stored.base_template_id else {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    "overlay preview requires a derived template or baseTemplateId",
                );
            };
            stored_base
        };
        let base = state.templates.get(&base_id).await;
        let base = match validate_single_layer_base(base.as_ref(), &base_id) {
            Ok(base) => base,
            Err(err) => return json_error(StatusCode::BAD_REQUEST, &err),
        };
        synthesize_template_content(&base.content, &overlay)
    } else if let Some(content) = req.content {
        content
    } else if let Some(raw_base) = req.base_template_id {
        let base_id = raw_base.trim().to_string();
        if base_id.is_empty() {
            return json_error(StatusCode::BAD_REQUEST, "baseTemplateId cannot be empty");
        }
        let base = state.templates.get(&base_id).await;
        match validate_single_layer_base(base.as_ref(), &base_id) {
            Ok(base) => base.content.clone(),
            Err(err) => return json_error(StatusCode::BAD_REQUEST, &err),
        }
    } else {
        let Some(template) = state.templates.get(&id).await else {
            return json_error(StatusCode::NOT_FOUND, "template not found");
        };
        template.content
    };
    if let Err(err) = validate_template_content(&content) {
        return json_error(StatusCode::BAD_REQUEST, &err);
    }

    let source_ids = unique_ids(&req.source_ids);
    let compiled = match state.compiler.preview_template(&content, &source_ids).await {
        Ok(compiled) => compiled,
        Err(err) => {
            let (status, msg) = compile_error_response(err);
            return json_error(status, &msg);
        }
    };
    let sing_box_check = if req.check {
        Some(run_sing_box_check(&compiled.raw_bytes).await)
    } else {
        None
    };

    (
        StatusCode::OK,
        Json(json!({
            "config": compiled.config,
            "matchedMap": compiled.matched_map,
            "totalNodes": compiled.total_nodes,
            "usedCount": compiled.used_count,
            "etag": compiled.etag,
            "singBoxCheck": sing_box_check,
        })),
    )
        .into_response()
}

pub async fn get_profile_compiled(
    State(state): State<WebState>,
    Path(id): Path<String>,
) -> Response {
    let Some(profile) = state.profiles.get(&id).await else {
        return json_error(StatusCode::NOT_FOUND, "profile not found");
    };
    match state.compiler.compile(&profile).await {
        Ok(compiled) => {
            let sing_box_check = run_sing_box_check(&compiled.raw_bytes).await;
            (
                StatusCode::OK,
                Json(json!({
                    "config": compiled.config,
                    "matchedMap": compiled.matched_map,
                    "totalNodes": compiled.total_nodes,
                    "usedCount": compiled.used_count,
                    "etag": compiled.etag,
                    "singBoxCheck": sing_box_check,
                })),
            )
                .into_response()
        }
        Err(err) => {
            let (status, msg) = compile_error_response(err);
            json_error(status, &msg)
        }
    }
}

pub async fn get_subscription(
    State(state): State<WebState>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Some(profile) = state.profiles.get_by_token(&token).await {
        state
            .source_manager
            .ensure_fresh_sources(&profile.source_ids, state.settings.source_refresh_ttl_secs)
            .await;
    }
    match state.compiler.compile_by_token(&token).await {
        Ok(compiled) => {
            if headers
                .get(header::IF_NONE_MATCH)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|header_val| etag_matches(header_val, &compiled.etag))
            {
                return StatusCode::NOT_MODIFIED.into_response();
            }
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
                .header(header::ETAG, compiled.etag)
                .body(Body::from(compiled.raw_bytes))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        Err(err) => {
            let (status, msg) = compile_error_response(err);
            json_error(status, &msg)
        }
    }
}

fn etag_matches(header_val: &str, expected: &str) -> bool {
    header_val.split(',').any(|candidate| {
        let trimmed = candidate.trim();
        let normalized = trimmed.strip_prefix("W/").unwrap_or(trimmed).trim();
        normalized == "*" || normalized == expected
    })
}

fn validate_and_normalize_nodes(nodes: Vec<Value>) -> Result<Vec<Value>, String> {
    const NON_PROXY_TYPES: &[&str] = &[
        "selector",
        "urltest",
        "direct",
        "block",
        "dns",
        "compatible",
        "wireguard",
    ];
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(nodes.len());

    for mut node in nodes {
        let Some(obj) = node.as_object_mut() else {
            return Err("nodes entries must be objects".to_string());
        };
        let typ = obj
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if typ.is_empty() {
            return Err("node entries must have a non-empty type".to_string());
        }
        if NON_PROXY_TYPES.contains(&typ) {
            return Err(format!("node type '{typ}' is not a valid proxy outbound"));
        }
        let tag = obj
            .get("tag")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if tag.is_empty() {
            return Err("node entries must have a non-empty tag".to_string());
        }

        let count = seen.entry(tag.clone()).or_insert(0);
        *count += 1;
        let final_tag = if *count == 1 && !used.contains(&tag) {
            used.insert(tag.clone());
            tag
        } else {
            let mut suffix_idx = if *count == 1 { 2 } else { *count };
            loop {
                let candidate = format!("{tag}-{suffix_idx}");
                if !used.contains(&candidate) {
                    used.insert(candidate.clone());
                    break candidate;
                }
                suffix_idx += 1;
            }
        };
        obj.insert("tag".to_string(), Value::String(final_tag));
        out.push(node);
    }

    Ok(out)
}

async fn run_sing_box_check(raw_bytes: &[u8]) -> Value {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "canto_studio_check_{}_{}.json",
        std::process::id(),
        nanos
    ));
    if let Err(err) = tokio::fs::write(&path, raw_bytes).await {
        return json!({
            "available": false,
            "ok": null,
            "stderr": format!("failed to stage config: {err}")
        });
    }

    let output = tokio::process::Command::new("sing-box")
        .args(["check", "-c"])
        .arg(&path)
        .output()
        .await;
    let _ = tokio::fs::remove_file(&path).await;

    match output {
        Ok(res) => {
            let stderr = String::from_utf8_lossy(&res.stderr).trim().to_string();
            json!({
                "available": true,
                "ok": res.status.success(),
                "stderr": if stderr.is_empty() { Value::Null } else { Value::String(stderr) }
            })
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            json!({ "available": false, "ok": null, "stderr": null })
        }
        Err(err) => {
            json!({
                "available": false,
                "ok": null,
                "stderr": err.to_string()
            })
        }
    }
}

fn compile_error_response(err: CompileError) -> (StatusCode, String) {
    match err {
        CompileError::TokenNotFound(_) => {
            (StatusCode::NOT_FOUND, "subscription not found".to_string())
        }
        CompileError::TemplateNotFound(_) => {
            (StatusCode::BAD_REQUEST, "template not found".to_string())
        }
        CompileError::SourceNotFound(id) => {
            (StatusCode::BAD_REQUEST, format!("source '{id}' not found"))
        }
        CompileError::EmptySources => (
            StatusCode::BAD_REQUEST,
            "at least one source is required".to_string(),
        ),
        CompileError::TokenAllocationFailed => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to allocate a unique profile token".to_string(),
        ),
        CompileError::SerializationError(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
    }
}

fn unique_ids(ids: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for id in ids {
        let id = id.trim();
        if id.is_empty() || out.iter().any(|existing| existing == id) {
            continue;
        }
        out.push(id.to_string());
    }
    out
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}
