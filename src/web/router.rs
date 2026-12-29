use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};

use crate::web::auth::{
    COOKIE_NAME, handle_capabilities, handle_change_password, handle_logout, handle_setup_password,
    handle_status, handle_verify_auth, require_admin_auth,
};
use crate::web::gateway::gateway_router;
use crate::web::state::WebState;
use crate::web::static_files::static_handler;
use crate::web::studio::api::{
    create_profile, create_source, create_template, delete_profile, delete_source, delete_template,
    detach_template, get_profile, get_profile_compiled, get_source, get_subscription, get_template,
    list_profiles, list_sources, list_templates, preview_template, refresh_source, update_profile,
    update_source, update_template,
};
use crate::web::studio::ruleset::{inspect_release, list_ruleset_presets};

pub fn create_app(state: WebState) -> Router {
    let auth_api = Router::new()
        .route("/auth/capabilities", get(handle_capabilities))
        .route("/auth/setup", post(handle_setup_password))
        .route("/auth/verify", post(handle_verify_auth))
        .route("/auth/logout", post(handle_logout));

    let mut protected_api = Router::new()
        .route("/status", get(handle_status))
        .route("/auth/password", post(handle_change_password));

    if state.settings.gateway {
        protected_api = protected_api.nest("/gateway", gateway_router());
    }

    if state.settings.studio && state.studio.is_some() {
        protected_api = protected_api
            .route("/sources", get(list_sources).post(create_source))
            .route(
                "/sources/{id}",
                get(get_source).put(update_source).delete(delete_source),
            )
            .route("/sources/{id}/refresh", post(refresh_source))
            .route("/templates", get(list_templates).post(create_template))
            .route(
                "/templates/{id}",
                get(get_template)
                    .put(update_template)
                    .delete(delete_template),
            )
            .route("/templates/{id}/preview", post(preview_template))
            .route("/templates/{id}/detach", post(detach_template))
            .route("/profiles", get(list_profiles).post(create_profile))
            .route(
                "/profiles/{id}",
                get(get_profile).put(update_profile).delete(delete_profile),
            )
            .route("/profiles/{id}/compiled", get(get_profile_compiled))
            .route("/rulesets/presets", get(list_ruleset_presets))
            .route("/rulesets/inspect-release", post(inspect_release));
    }

    let protected_api =
        protected_api
            .fallback(api_fallback_404)
            .layer(middleware::from_fn_with_state(
                state.clone(),
                require_admin_auth,
            ));

    let mut api = Router::new().merge(auth_api);
    if !state.settings.gateway {
        api = api
            .route("/gateway", any(api_fallback_404))
            .route("/gateway/{*rest}", any(api_fallback_404));
    }
    let api = api
        .merge(protected_api)
        .layer(middleware::from_fn(same_origin_write_guard));

    let mut router = Router::new();
    if state.settings.studio && state.studio.is_some() {
        router = router.route("/sub/{token}", get(get_subscription));
    } else {
        router = router.route("/sub/{token}", get(api_fallback_404));
    }

    router
        .nest("/api", api)
        .fallback(static_handler)
        .with_state(state)
}

async fn same_origin_write_guard(request: axum::extract::Request, next: Next) -> Response {
    if is_write_method(request.method())
        && is_cross_site_cookie_request(request.uri().path(), request.headers())
    {
        return Response::builder()
            .status(StatusCode::FORBIDDEN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"error":"Forbidden: cross-site cookie write request rejected"}"#,
            ))
            .unwrap_or_else(|_| StatusCode::FORBIDDEN.into_response());
    }
    next.run(request).await
}

fn is_write_method(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

fn is_cross_site_cookie_request(path: &str, headers: &HeaderMap) -> bool {
    if crate::web::auth::extract_bearer_token(headers).is_some() {
        return false;
    }
    let is_setup_path = path == "/auth/setup" || path == "/api/auth/setup";
    if !is_setup_path && !has_session_cookie(headers) {
        return false;
    }
    if let Some(sfs) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok())
        && sfs.trim().eq_ignore_ascii_case("cross-site")
    {
        return true;
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        return !origin_matches_host(origin, headers.get(header::HOST));
    }
    false
}

fn has_session_cookie(headers: &HeaderMap) -> bool {
    let prefix = format!("{COOKIE_NAME}=");
    headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|raw| raw.split(';').any(|item| item.trim().starts_with(&prefix)))
}

fn origin_matches_host(origin: &HeaderValue, host: Option<&HeaderValue>) -> bool {
    let Ok(origin_str) = origin.to_str() else {
        return false;
    };
    let trimmed = origin_str.trim();
    if trimmed.eq_ignore_ascii_case("null") {
        return false;
    }
    let Some(host_val) = host.and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(parsed) = reqwest::Url::parse(trimmed) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(origin_host) = parsed.host_str() else {
        return false;
    };
    let origin_authority = match parsed.port() {
        Some(port) => format!("{origin_host}:{port}"),
        None => origin_host.to_string(),
    };
    let req_host = normalize_host_header(host_val, parsed.scheme());
    let origin_norm = normalize_host_header(&origin_authority, parsed.scheme());
    origin_norm.eq_ignore_ascii_case(&req_host)
}

fn normalize_host_header(raw: &str, scheme: &str) -> String {
    let trimmed = raw.trim();
    let default_port = if scheme == "https" { ":443" } else { ":80" };
    if let Some(stripped) = trimmed.strip_suffix(default_port) {
        stripped.to_string()
    } else {
        trimmed.to_string()
    }
}

async fn api_fallback_404() -> Response {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"error":"Not Found"}"#))
        .unwrap_or_else(|_| StatusCode::NOT_FOUND.into_response())
}
