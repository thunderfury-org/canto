pub mod dto;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_core::Stream;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::convert::Infallible;
use std::fs;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use crate::config::{
    GatewayConfig, HttpFetcher, Ipv6Policy, OverlayOptions, RuntimeConfigEngine,
    RuntimeNetworkHints, SingBoxValidator, SourceLocator, extract_runtime_network_hints,
    has_sniff_rule, load_gateway_config, read_runtime_json,
};
use crate::control::{
    ConfigChangeTier, GatewayControlHandle, LogFilter, LogSource, StandbyInstallOverrides,
};
use crate::error::{CantoError, Result};
use crate::network::{
    DiagnosticWarning, GatewayDiagnosticsInput, NetworkGuard, check_bridge_nf_tproxy_diagnostic,
    check_fw4_syn_flood_diagnostic, check_ipv6_forwarding_diagnostic, collect_gateway_diagnostics,
    missing_sniff_diagnostic, protected_web_port,
};
use crate::singbox::{GitHubReleaseClient, check_sing_box, resolve_binary_paths};
use crate::web::gateway::dto::{
    ApplyGatewayConfigResponse, GatewayActionDto, GatewayConfigDto, GatewayConfigResponse,
    GatewayHttpStatusResponse, LogsQuery, LogsResponse, OptionalForceRequest, PreviewNftRequest,
    PreviewNftResponse, RefreshCnIpDto, RefreshNetworkDto, RefreshSourceDto, SingBoxCheckDto,
    SingBoxCheckRequest, SingBoxInstallRequest, SingBoxUpdateDto, SingBoxUpdateRequest,
    TestSourceRequest, TestSourceResponse,
};
use crate::web::state::WebState;

pub fn gateway_router() -> Router<WebState> {
    Router::new()
        .route("/status", get(get_status))
        .route("/config", get(get_config).put(put_config))
        .route("/config/test-source", post(test_source))
        .route("/config/preview-nft", post(preview_nft))
        .route("/start", post(start_gateway))
        .route("/stop", post(stop_gateway))
        .route("/restart", post(restart_sing_box))
        .route("/refresh/source", post(refresh_source))
        .route("/refresh/cn-ip", post(refresh_cn_ip))
        .route("/refresh/network", post(refresh_network))
        .route("/singbox/check", post(singbox_check))
        .route("/singbox/install", post(singbox_install))
        .route("/singbox/update", post(singbox_update))
        .route("/singbox/rollback", post(singbox_rollback))
        .route("/logs", get(get_logs))
        .route("/logs/stream", get(stream_logs))
}

async fn get_status(State(state): State<WebState>) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    let mut snap = handle.snapshot();
    let cfg = match load_gateway_config(&state.work_dir) {
        Ok(Some(c)) => c,
        Ok(None) => GatewayConfig::default_for_work_dir(&state.work_dir),
        Err(err) => {
            if snap.last_error.is_none() {
                snap.last_error = Some(err.to_string());
            }
            GatewayConfig::default_for_work_dir(&state.work_dir)
        }
    };
    let web_settings = state.settings.clone();
    let capture_active = snap.network_capture_active;
    let diag_res = tokio::task::spawn_blocking(move || {
        let runtime_json = read_runtime_json(&cfg.singbox.config_path);
        collect_gateway_diagnostics(GatewayDiagnosticsInput {
            config: &cfg,
            web_settings: &web_settings,
            runtime_json: runtime_json.as_ref(),
            network_capture_active: capture_active,
        })
    })
    .await;
    let diagnostics = match diag_res {
        Ok(d) => d,
        Err(err) => {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("diagnostics task failed: {err}"),
            );
        }
    };
    let body = GatewayHttpStatusResponse::from_parts(snap, diagnostics);
    (StatusCode::OK, Json(body)).into_response()
}

async fn get_config(State(state): State<WebState>) -> Response {
    match load_gateway_config(&state.work_dir) {
        Ok(Some(cfg)) => (
            StatusCode::OK,
            Json(GatewayConfigResponse {
                initialized: true,
                config: cfg.into(),
                load_error: None,
            }),
        )
            .into_response(),
        Ok(None) => (
            StatusCode::OK,
            Json(GatewayConfigResponse {
                initialized: false,
                config: GatewayConfig::default_for_work_dir(&state.work_dir).into(),
                load_error: None,
            }),
        )
            .into_response(),
        Err(err) => (
            StatusCode::OK,
            Json(GatewayConfigResponse {
                initialized: false,
                config: GatewayConfig::default_for_work_dir(&state.work_dir).into(),
                load_error: Some(err.to_string()),
            }),
        )
            .into_response(),
    }
}

async fn put_config(State(state): State<WebState>, Json(dto): Json<GatewayConfigDto>) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    let candidate: GatewayConfig = dto.into();
    if let Err(err) = candidate.validate_structure() {
        return canto_error_response(err);
    }

    match handle.apply_gateway_config(candidate.clone()).await {
        Ok(action) => {
            let saved_cfg = load_gateway_config(&state.work_dir)
                .ok()
                .flatten()
                .unwrap_or(candidate);
            let warnings =
                collect_apply_warnings(saved_cfg.clone(), action.network_capture_active).await;
            let updated_nft = action.updated_nft;
            (
                StatusCode::OK,
                Json(ApplyGatewayConfigResponse {
                    updated_nft,
                    restarted_sing_box: action.restarted_sing_box,
                    rolled_back: false,
                    warnings,
                    config: saved_cfg.into(),
                    message: action.message,
                    lifecycle: action.lifecycle,
                    config_tier: action.config_tier,
                    error: None,
                }),
            )
                .into_response()
        }
        Err(CantoError::ConfigRolledBack(reason)) => {
            let msg = CantoError::ConfigRolledBack(reason).to_string();
            let current_cfg = load_gateway_config(&state.work_dir)
                .ok()
                .flatten()
                .unwrap_or_else(|| GatewayConfig::default_for_work_dir(&state.work_dir));
            let snap = handle.snapshot();
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApplyGatewayConfigResponse {
                    updated_nft: false,
                    restarted_sing_box: false,
                    rolled_back: true,
                    warnings: Vec::new(),
                    config: current_cfg.into(),
                    message: msg.clone(),
                    lifecycle: snap.lifecycle,
                    config_tier: Some(ConfigChangeTier::Tier2RestartRequired),
                    error: Some(msg),
                }),
            )
                .into_response()
        }
        Err(err) => canto_error_response(err),
    }
}

async fn test_source(
    State(state): State<WebState>,
    Json(req): Json<TestSourceRequest>,
) -> Response {
    let base_cfg = load_gateway_config(&state.work_dir)
        .ok()
        .flatten()
        .unwrap_or_else(|| GatewayConfig::default_for_work_dir(&state.work_dir));
    let locator = match SourceLocator::parse(&req.source) {
        Ok(l) => l,
        Err(err) => return canto_error_response(err),
    };
    let network = req
        .network
        .map(Into::into)
        .unwrap_or_else(|| base_cfg.network.clone());
    if let Err(err) = network.validate() {
        return canto_error_response(err);
    }

    let binary = req
        .binary
        .unwrap_or_else(|| base_cfg.singbox.binary.clone());
    let binary_paths = resolve_binary_paths(&binary, &state.work_dir);
    let clash_api_listen = match req.clash_api_listen {
        Some(raw) => {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        None => base_cfg.singbox.clash_api_listen,
    };
    let overlay_opts = OverlayOptions {
        hosts_enabled: req.hosts_enabled.unwrap_or(base_cfg.singbox.hosts_enabled),
        hosts_paths: req.hosts_paths.unwrap_or(base_cfg.singbox.hosts_paths),
        clash_api_listen,
    };

    let stage_dir = match TempStageDir::create("canto-test-source") {
        Ok(d) => d,
        Err(err) => return canto_error_response(err),
    };
    let engine = RuntimeConfigEngine::new(
        locator,
        network,
        stage_dir.path().to_path_buf(),
        stage_dir.path().join("config.json"),
        HttpFetcher::default(),
        SingBoxValidator::from_paths(binary_paths),
    )
    .with_overlay_options(overlay_opts);

    match engine.stage_candidate().await {
        Ok(staged) => {
            let sniff = has_sniff_rule(&staged.overlayed);
            let mut warnings = Vec::new();
            if let Some(w) = missing_sniff_diagnostic(Some(&staged.overlayed)) {
                warnings.push(w);
            }
            (
                StatusCode::OK,
                Json(TestSourceResponse {
                    ok: true,
                    message: "Source fetched, overlayed, and validated successfully".to_string(),
                    fakeip_ipv4: staged.hints.fakeip_ipv4,
                    fakeip_ipv6: staged.hints.fakeip_ipv6,
                    clash_api_port: staged.hints.clash_api_port,
                    has_sniff_rule: sniff,
                    warnings,
                }),
            )
                .into_response()
        }
        Err(err) => canto_error_response(err),
    }
}

async fn preview_nft(
    State(state): State<WebState>,
    Json(req): Json<PreviewNftRequest>,
) -> Response {
    let network: crate::config::NetworkSettings = req.network.into();
    if let Err(err) = network.validate() {
        return canto_error_response(err);
    }

    let work_dir = state.work_dir.clone();
    let web_port = protected_web_port(&state.settings);
    let override_fakeip = req.fakeip_ipv4;
    let override_fakeip_v6 = req.fakeip_ipv6;
    let override_api_port = req.clash_api_port;
    let preview_res = tokio::task::spawn_blocking(move || -> Result<PreviewNftResponse> {
        let base_hints = load_gateway_config(&work_dir)
            .ok()
            .flatten()
            .and_then(|cfg| read_runtime_json(&cfg.singbox.config_path))
            .map(|v| extract_runtime_network_hints(&v))
            .unwrap_or_default();
        let hints = RuntimeNetworkHints {
            fakeip_ipv4: override_fakeip.unwrap_or(base_hints.fakeip_ipv4),
            fakeip_ipv6: override_fakeip_v6.unwrap_or(base_hints.fakeip_ipv6),
            clash_api_port: override_api_port.or(base_hints.clash_api_port),
        };
        let ruleset =
            NetworkGuard::dump_ruleset_with_web_port(&network, &work_dir, &hints, web_port)?;
        let warnings =
            host_network_warnings(network.fwmark, network.lan, network.docker, network.ipv6);
        Ok(PreviewNftResponse { ruleset, warnings })
    })
    .await;

    match preview_res {
        Ok(Ok(resp)) => (StatusCode::OK, Json(resp)).into_response(),
        Ok(Err(err)) => canto_error_response(err),
        Err(err) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("nft preview task failed: {err}"),
        ),
    }
}

async fn start_gateway(State(state): State<WebState>) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    match handle.start_gateway().await {
        Ok(resp) => (StatusCode::OK, Json(GatewayActionDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn stop_gateway(State(state): State<WebState>) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    match handle.stop_gateway().await {
        Ok(resp) => (StatusCode::OK, Json(GatewayActionDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn restart_sing_box(State(state): State<WebState>) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    match handle.restart_sing_box().await {
        Ok(resp) => (StatusCode::OK, Json(GatewayActionDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn refresh_source(State(state): State<WebState>, body: Bytes) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    let req: OptionalForceRequest = match parse_optional_json(&body) {
        Ok(r) => r,
        Err(err) => return canto_error_response(err),
    };
    match handle.refresh_source(req.force).await {
        Ok(resp) => (StatusCode::OK, Json(RefreshSourceDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn refresh_cn_ip(State(state): State<WebState>, body: Bytes) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    let req: OptionalForceRequest = match parse_optional_json(&body) {
        Ok(r) => r,
        Err(err) => return canto_error_response(err),
    };
    match handle.refresh_cn_ip(req.force).await {
        Ok(resp) => (StatusCode::OK, Json(RefreshCnIpDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn refresh_network(State(state): State<WebState>, body: Bytes) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    let req: OptionalForceRequest = match parse_optional_json(&body) {
        Ok(r) => r,
        Err(err) => return canto_error_response(err),
    };
    match handle.refresh_network(req.force).await {
        Ok(resp) => (StatusCode::OK, Json(RefreshNetworkDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn singbox_check(State(state): State<WebState>, body: Bytes) -> Response {
    let req: SingBoxCheckRequest = match parse_optional_json(&body) {
        Ok(r) => r,
        Err(err) => return canto_error_response(err),
    };
    let mut cfg = load_gateway_config(&state.work_dir)
        .ok()
        .flatten()
        .unwrap_or_else(|| GatewayConfig::default_for_work_dir(&state.work_dir));
    if let Some(binary) = req.binary
        && !binary.as_os_str().is_empty()
    {
        cfg.singbox.binary = binary;
    }
    if let Some(api_base_url) = req.api_base_url {
        let trimmed = api_base_url.trim();
        cfg.singbox.update.api_base_url = (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    if let Some(target) = req.target {
        let trimmed = target.trim();
        cfg.singbox.update.target = (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    if let Err(err) = cfg.singbox.update.validate() {
        return canto_error_response(err);
    }
    let client = match GitHubReleaseClient::new(cfg.singbox.update.api_base_url.as_deref()) {
        Ok(c) => c,
        Err(err) => return canto_error_response(err),
    };
    let paths = resolve_binary_paths(&cfg.singbox.binary, &state.work_dir);
    match check_sing_box(&paths, &cfg.singbox.update, req.version.as_deref(), &client).await {
        Ok(report) => (StatusCode::OK, Json(SingBoxCheckDto::from(report))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn singbox_install(State(state): State<WebState>, body: Bytes) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    let req: SingBoxInstallRequest = match parse_optional_json(&body) {
        Ok(r) => r,
        Err(err) => return canto_error_response(err),
    };
    let overrides = StandbyInstallOverrides {
        binary: req.binary,
        download_mirrors: req.download_mirrors,
        api_base_url: req.api_base_url,
        target: req.target,
    };
    match handle
        .install_sing_box_standby(req.version, req.force, overrides)
        .await
    {
        Ok(resp) => (StatusCode::OK, Json(GatewayActionDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn singbox_update(State(state): State<WebState>, body: Bytes) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    let req: SingBoxUpdateRequest = match parse_optional_json(&body) {
        Ok(r) => r,
        Err(err) => return canto_error_response(err),
    };
    match handle.update_sing_box(req.version, req.force).await {
        Ok(resp) => (StatusCode::OK, Json(SingBoxUpdateDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn singbox_rollback(State(state): State<WebState>) -> Response {
    let Some(handle) = require_gateway(&state) else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway control handle unavailable",
        );
    };
    match handle.rollback_sing_box().await {
        Ok(resp) => (StatusCode::OK, Json(SingBoxUpdateDto::from(resp))).into_response(),
        Err(err) => canto_error_response(err),
    }
}

async fn get_logs(State(state): State<WebState>, Query(query): Query<LogsQuery>) -> Response {
    let filter = match build_log_filter(&query) {
        Ok(f) => f,
        Err(err) => return canto_error_response(err),
    };
    let entries = state.log_buffer.snapshot(&filter);
    (StatusCode::OK, Json(LogsResponse { entries })).into_response()
}

async fn stream_logs(State(state): State<WebState>, Query(query): Query<LogsQuery>) -> Response {
    let mut filter = match build_log_filter(&query) {
        Ok(f) => f,
        Err(err) => return canto_error_response(err),
    };
    // Replay all matching entries in the bounded buffer before switching to live tail.
    filter.limit = None;

    let (replay, last_seq, mut rx) = state.log_buffer.subscribe_filtered(&filter);
    let mut shutdown_rx = state.shutdown_rx.clone();
    let (tx, stream_rx) = mpsc::channel::<std::result::Result<Event, Infallible>>(128);

    tokio::spawn(async move {
        for entry in replay {
            if *shutdown_rx.borrow() {
                return;
            }
            if let Some(event) = encode_log_event(&entry)
                && tx.send(Ok(event)).await.is_err()
            {
                return;
            }
        }

        loop {
            let next_entry = tokio::select! {
                _ = tx.closed() => return,
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        return;
                    }
                    continue;
                }
                msg = rx.recv() => match msg {
                    Ok(entry) => entry,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                }
            };
            if next_entry.seq <= last_seq || !filter.matches(&next_entry) {
                continue;
            }
            if let Some(event) = encode_log_event(&next_entry)
                && tx.send(Ok(event)).await.is_err()
            {
                return;
            }
        }
    });

    Sse::new(ChannelEventStream(stream_rx))
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("keep-alive"),
        )
        .into_response()
}

struct ChannelEventStream(mpsc::Receiver<std::result::Result<Event, Infallible>>);

impl Stream for ChannelEventStream {
    type Item = std::result::Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

fn encode_log_event(entry: &crate::control::LogEntry) -> Option<Event> {
    let json = serde_json::to_string(entry).ok()?;
    Some(Event::default().id(entry.seq.to_string()).data(json))
}

fn build_log_filter(query: &LogsQuery) -> Result<LogFilter> {
    let source = match query.source.as_deref() {
        Some(raw) if !raw.trim().is_empty() => match LogSource::parse(raw) {
            Some(s) => Some(s),
            None => {
                return Err(CantoError::InvalidInput(format!(
                    "invalid log source '{raw}'; expected 'canto' or 'sing_box'"
                )));
            }
        },
        _ => None,
    };
    let level = query
        .level
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    Ok(LogFilter {
        source,
        level,
        limit: query.limit,
    })
}

fn require_gateway(state: &WebState) -> Option<&GatewayControlHandle> {
    state.gateway.as_ref()
}

fn parse_optional_json<T: DeserializeOwned + Default>(body: &[u8]) -> Result<T> {
    let trimmed = body.trim_ascii();
    if trimmed.is_empty() {
        return Ok(T::default());
    }
    serde_json::from_slice(trimmed)
        .map_err(|err| CantoError::InvalidInput(format!("invalid JSON body: {err}")))
}

async fn collect_apply_warnings(
    cfg: GatewayConfig,
    network_capture_active: bool,
) -> Vec<DiagnosticWarning> {
    tokio::task::spawn_blocking(move || {
        let mut warnings = Vec::new();
        let runtime_json = read_runtime_json(&cfg.singbox.config_path);
        if let Some(w) = missing_sniff_diagnostic(runtime_json.as_ref()) {
            warnings.push(w);
        }
        if network_capture_active {
            warnings.extend(host_network_warnings(
                cfg.network.fwmark,
                cfg.network.lan,
                cfg.network.docker,
                cfg.network.ipv6,
            ));
        }
        warnings
    })
    .await
    .unwrap_or_default()
}

fn host_network_warnings(
    fwmark: u32,
    lan: bool,
    docker: bool,
    ipv6: Ipv6Policy,
) -> Vec<DiagnosticWarning> {
    let mut warnings = Vec::new();
    if let Some(w) = check_fw4_syn_flood_diagnostic(fwmark) {
        warnings.push(w);
    }
    if let Some(w) = check_bridge_nf_tproxy_diagnostic(lan, docker, ipv6) {
        warnings.push(w);
    }
    if let Some(w) = check_ipv6_forwarding_diagnostic(ipv6, lan, docker) {
        warnings.push(w);
    }
    warnings
}

fn canto_error_response(err: CantoError) -> Response {
    let status = match err {
        CantoError::Conflict(_) => StatusCode::CONFLICT,
        CantoError::InvalidInput(_) | CantoError::Config(_) | CantoError::SingBoxNotFound(_) => {
            StatusCode::BAD_REQUEST
        }
        CantoError::NotFound(_) => StatusCode::NOT_FOUND,
        CantoError::Forbidden(_) => StatusCode::FORBIDDEN,
        CantoError::Io(_)
        | CantoError::Json(_)
        | CantoError::Network(_)
        | CantoError::Web(_)
        | CantoError::Process(_)
        | CantoError::ConfigRolledBack(_)
        | CantoError::CommandFailed { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_error(status, &err.to_string())
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

struct TempStageDir(PathBuf);

impl TempStageDir {
    fn create(prefix: &str) -> Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempStageDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
