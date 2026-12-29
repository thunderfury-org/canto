use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::api::{
    compile_error_response, deserialize_optional_nullable, json_error, run_sing_box_check,
    unique_ids,
};
use crate::error::CantoError;
use crate::web::state::WebState;
use crate::web::studio::model::{
    TemplateOverlay, new_template_id, now_rfc3339, synthesize_template_content,
    validate_single_layer_base, validate_template_content, validate_template_overlay,
};
use crate::web::studio::store::{TemplateDetachPatch, TemplateUpdatePatch};
use crate::web::studio::template_cascade::{
    DerivedTemplateUpdate, build_delete_template_conflict_message,
};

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
    pub derived_updates: Option<Vec<DerivedTemplateUpdate>>,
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

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewTemplateRequest {
    pub content: Option<Value>,
    pub base_template_id: Option<String>,
    pub base_content: Option<Value>,
    pub overlay: Option<TemplateOverlay>,
    #[serde(default)]
    pub source_ids: Vec<String>,
    #[serde(default)]
    pub check: bool,
}

fn template_error_response(err: CantoError) -> Response {
    match err {
        CantoError::InvalidInput(msg) => json_error(StatusCode::BAD_REQUEST, &msg),
        CantoError::NotFound(msg) => json_error(StatusCode::NOT_FOUND, &msg),
        CantoError::Conflict(msg) => json_error(StatusCode::CONFLICT, &msg),
        other => json_error(StatusCode::INTERNAL_SERVER_ERROR, &other.to_string()),
    }
}

pub async fn list_templates(State(state): State<WebState>) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    (StatusCode::OK, Json(studio.templates.list().await)).into_response()
}

pub async fn get_template(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    match studio.templates.get(&id).await {
        Some(template) => (StatusCode::OK, Json(template)).into_response(),
        None => json_error(StatusCode::NOT_FOUND, "template not found"),
    }
}

pub async fn create_template(
    State(state): State<WebState>,
    Json(req): Json<CreateTemplateRequest>,
) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let name = req.name.trim();
    if name.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "name is required");
    }

    match studio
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
        Err(err) => template_error_response(err),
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

    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let patch = TemplateUpdatePatch {
        name: req.name.map(|n| n.trim().to_string()),
        description: req.description.map(|d| d.trim().to_string()),
        base_template_id: req.base_template_id,
        overlay: req.overlay,
        content: req.content,
        derived_updates: req.derived_updates,
    };

    match studio
        .templates
        .update_checked(&id, patch, req.base_updated_at.as_deref(), req.force)
        .await
    {
        Ok((saved, updated_children)) => {
            let mut resp = (StatusCode::OK, Json(saved)).into_response();
            if !updated_children.is_empty() {
                let stamps: Vec<_> = updated_children
                    .iter()
                    .filter_map(|child| {
                        child
                            .updated_at
                            .as_deref()
                            .map(|ts| json!({ "id": child.id, "updatedAt": ts }))
                    })
                    .collect();
                if let Ok(encoded) = serde_json::to_string(&stamps)
                    && let Ok(val) = HeaderValue::from_str(&encoded)
                {
                    resp.headers_mut()
                        .insert(HeaderName::from_static("x-derived-updated-at"), val);
                }
            }
            resp
        }
        Err(err) => template_error_response(err),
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

    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let patch = TemplateDetachPatch {
        name: req.name.map(|n| n.trim().to_string()),
        description: req.description.map(|d| d.trim().to_string()),
        overlay: req.overlay,
    };

    match studio
        .templates
        .detach_checked(&id, patch, req.base_updated_at.as_deref(), req.force)
        .await
    {
        Ok(saved) => (StatusCode::OK, Json(saved)).into_response(),
        Err(err) => template_error_response(err),
    }
}

pub async fn delete_template(State(state): State<WebState>, Path(id): Path<String>) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
    let derived = studio.templates.find_by_base(&id).await;
    let used_by = studio.profiles.find_by_template(&id).await;
    if let Some(msg) = build_delete_template_conflict_message(&derived, &used_by) {
        return json_error(StatusCode::CONFLICT, &msg);
    }

    match studio.templates.delete(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => json_error(StatusCode::NOT_FOUND, "template not found"),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

pub async fn preview_template(
    State(state): State<WebState>,
    Path(id): Path<String>,
    Json(req): Json<PreviewTemplateRequest>,
) -> Response {
    let Some(studio) = state.studio() else {
        return json_error(StatusCode::NOT_FOUND, "Web Studio is disabled");
    };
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
            let Some(stored) = studio.templates.get(&id).await else {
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
        let base = studio.templates.get(&base_id).await;
        let base = match validate_single_layer_base(base.as_ref(), &base_id) {
            Ok(base) => base,
            Err(err) => return json_error(StatusCode::BAD_REQUEST, &err),
        };
        if let Some(base_content) = req.base_content {
            if let Err(err) = validate_template_content(&base_content) {
                return json_error(StatusCode::BAD_REQUEST, &err);
            }
            synthesize_template_content(&base_content, &overlay)
        } else {
            synthesize_template_content(&base.content, &overlay)
        }
    } else if req.base_content.is_some() {
        return json_error(StatusCode::BAD_REQUEST, "baseContent requires overlay");
    } else if let Some(content) = req.content {
        content
    } else if let Some(raw_base) = req.base_template_id {
        let base_id = raw_base.trim().to_string();
        if base_id.is_empty() {
            return json_error(StatusCode::BAD_REQUEST, "baseTemplateId cannot be empty");
        }
        let base = studio.templates.get(&base_id).await;
        match validate_single_layer_base(base.as_ref(), &base_id) {
            Ok(base) => base.content.clone(),
            Err(err) => return json_error(StatusCode::BAD_REQUEST, &err),
        }
    } else {
        let Some(template) = studio.templates.get(&id).await else {
            return json_error(StatusCode::NOT_FOUND, "template not found");
        };
        template.content
    };
    if let Err(err) = validate_template_content(&content) {
        return json_error(StatusCode::BAD_REQUEST, &err);
    }

    let source_ids = unique_ids(&req.source_ids);
    let compiled = match studio
        .compiler
        .preview_template(&content, &source_ids)
        .await
    {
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
