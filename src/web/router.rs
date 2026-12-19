use axum::Router;
use axum::body::Body;
use axum::http::{StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use tower_http::cors::{Any, CorsLayer};

use crate::web::auth::{handle_logout, handle_status, handle_verify_auth, require_admin_auth};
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
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let auth_api = Router::new()
        .route("/auth/verify", post(handle_verify_auth))
        .route("/auth/logout", post(handle_logout));

    let protected_api = Router::new()
        .route("/status", get(handle_status))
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
        .route("/rulesets/inspect-release", post(inspect_release))
        .fallback(api_fallback_404)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_admin_auth,
        ));

    let api = Router::new().merge(auth_api).merge(protected_api);

    Router::new()
        .route("/sub/{token}", get(get_subscription))
        .nest("/api", api)
        .fallback(static_handler)
        .layer(cors)
        .with_state(state)
}

async fn api_fallback_404() -> Response {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"error":"Not Found"}"#))
        .unwrap_or_else(|_| StatusCode::NOT_FOUND.into_response())
}
