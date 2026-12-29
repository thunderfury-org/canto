pub use super::api_templates::{
    CreateTemplateRequest, DetachTemplateRequest, PreviewTemplateRequest, UpdateTemplateRequest,
    create_template, delete_template, detach_template, get_template, list_templates,
    preview_template, update_template,
};
use crate::web::state::WebState;
use crate::web::studio::compiler::CompileError;
use crate::web::studio::manager::is_http_url;
use crate::web::studio::model::{
    NodeSource, Profile, RenameRule, SourceKind, new_profile_id, new_source_id,
    normalize_custom_tags, normalize_pattern, normalize_prefix, normalize_protocols,
    normalize_rename_rules, now_rfc3339, validate_filter_regex, validate_rename_regex,
};
use axum::Json;
use axum::body::Body;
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

pub(super) fn deserialize_optional_nullable<'de, T, D>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

pub async fn list_sources(State(state): State<WebState>) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    (StatusCode::OK, Json(studio.sources.list().await)).into_response()
}

pub async fn get_source(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    match studio.sources.get(&id).await {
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

    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    if let Some(nodes) = req.nodes.filter(|nodes| !nodes.is_empty()) {
        match validate_and_normalize_nodes(nodes) {
            Ok(valid) => source.mark_active(valid),
            Err(err) => return json_error(StatusCode::BAD_REQUEST, &err),
        }
    } else if let Err(err) = studio.source_manager.ingest(&mut source).await {
        return json_error(StatusCode::BAD_REQUEST, &err);
    }

    match studio.sources.insert(source).await {
        Ok(saved) => (StatusCode::CREATED, Json(saved)).into_response(),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn update_source(
    State(state): State<WebState>,
    Path(id): Path<String>,
    Json(req): Json<UpdateSourceRequest>,
) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let Some(mut source) = studio.sources.get(&id).await else {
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
                    studio.source_manager.clear_cooldown(&source.id);
                    if let Err(err) = studio.source_manager.ingest(&mut source).await {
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
                    if let Err(err) = studio.source_manager.ingest(&mut source).await {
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

    match studio.sources.replace(source).await {
        Ok(Some(saved)) => (StatusCode::OK, Json(saved)).into_response(),
        Ok(None) => json_error(StatusCode::NOT_FOUND, "source not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn delete_source(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let empty_risk = studio.profiles.check_source_removal(&id).await;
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

    match studio.sources.delete(&id).await {
        Ok(true) => {
            if let Err(err) = studio.profiles.unbind_source(&id).await {
                return json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string());
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "source not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn refresh_source(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    match studio.source_manager.refresh(&id).await {
        Ok(Some(saved)) => (StatusCode::OK, Json(saved)).into_response(),
        Ok(None) => json_error(StatusCode::NOT_FOUND, "source not found"),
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
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let base = state.settings.resolve_public_url();
    let profiles: Vec<Profile> = studio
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
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let name = req.name.trim();
    if name.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "name is required");
    }
    let source_ids = unique_ids(&req.source_ids);
    if let Err(err) = studio
        .compiler
        .validate_refs(&req.template_id, &source_ids)
        .await
    {
        let (status, msg) = compile_error_response(err);
        return json_error(status, &msg);
    }

    let token = match studio.compiler.allocate_unique_token().await {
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

    match studio.profiles.insert(profile).await {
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
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let Some(mut profile) = studio.profiles.get(&id).await else {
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
    if let Err(err) = studio
        .compiler
        .validate_refs(&profile.template_id, &profile.source_ids)
        .await
    {
        let (status, msg) = compile_error_response(err);
        return json_error(status, &msg);
    }
    if req.rotate_token {
        match studio.compiler.allocate_unique_token().await {
            Ok(token) => profile.token = token,
            Err(err) => {
                let (status, msg) = compile_error_response(err);
                return json_error(status, &msg);
            }
        }
    }
    profile.updated_at = Some(now_rfc3339());

    match studio.profiles.replace(profile).await {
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
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    match studio.profiles.delete(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => json_error(StatusCode::NOT_FOUND, "profile not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn get_profile(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    match studio.profiles.get(&id).await {
        Some(profile) => (
            StatusCode::OK,
            Json(profile.with_public_url(&state.settings.resolve_public_url())),
        )
            .into_response(),
        None => json_error(StatusCode::NOT_FOUND, "profile not found"),
    }
}

pub async fn get_profile_compiled(
    State(state): State<WebState>,
    Path(id): Path<String>,
) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let Some(profile) = studio.profiles.get(&id).await else {
        return json_error(StatusCode::NOT_FOUND, "profile not found");
    };
    match studio.compiler.compile(&profile).await {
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
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    if let Some(profile) = studio.profiles.get_by_token(&token).await {
        studio
            .source_manager
            .ensure_fresh_sources(&profile.source_ids, state.settings.source_refresh_ttl_secs)
            .await;
    }
    match studio.compiler.compile_by_token(&token).await {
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

pub(super) async fn run_sing_box_check(raw_bytes: &[u8]) -> Value {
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

pub(super) fn compile_error_response(err: CompileError) -> (StatusCode, String) {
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

pub(super) fn unique_ids(ids: &[String]) -> Vec<String> {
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

pub(super) fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}
