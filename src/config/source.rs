use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tracing::info;

use crate::error::{CantoError, Result};

const MAX_SOURCE_BYTES: u64 = 10 * 1024 * 1024;
pub const SOURCE_CACHE_FILE: &str = "source-cache.json";
pub const SOURCE_CACHE_META_FILE: &str = "source-cache.meta.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceLocatorKind {
    Url,
    File,
}

impl SourceLocatorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Url => "url",
            Self::File => "file",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceLocator {
    File(PathBuf),
    Url(String),
}

impl SourceLocator {
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(CantoError::Config(
                "sing-box source is required (singbox.source in work_dir/gateway.json)".to_string(),
            ));
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            return Ok(Self::Url(trimmed.to_string()));
        }
        Ok(Self::File(PathBuf::from(trimmed)))
    }

    pub fn is_url(&self) -> bool {
        matches!(self, Self::Url(_))
    }

    pub fn kind(&self) -> SourceLocatorKind {
        match self {
            Self::Url(_) => SourceLocatorKind::Url,
            Self::File(_) => SourceLocatorKind::File,
        }
    }
}

impl fmt::Display for SourceLocator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(f, "{}", path.display()),
            Self::Url(url) => write!(f, "{url}"),
        }
    }
}

/// Shared HTTP conditional request validators (`ETag` / `Last-Modified`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpValidators {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
}

impl HttpValidators {
    pub fn is_empty(&self) -> bool {
        self.etag.is_none() && self.last_modified.is_none()
    }
}

pub type FetchCondition = HttpValidators;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionalFetchResult {
    NotModified(HttpValidators),
    Modified {
        body: String,
        validators: HttpValidators,
    },
}

pub trait SourceFetcher: Send + Sync {
    fn fetch(&self, url: &str) -> impl Future<Output = Result<String>> + Send;

    fn fetch_conditional(
        &self,
        url: &str,
        _condition: &FetchCondition,
    ) -> impl Future<Output = Result<ConditionalFetchResult>> + Send {
        async move {
            let body = self.fetch(url).await?;
            Ok(ConditionalFetchResult::Modified {
                body,
                validators: HttpValidators::default(),
            })
        }
    }
}

#[derive(Debug, Clone)]
pub struct HttpFetcher {
    client: reqwest::Client,
    timeout: Duration,
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self {
            client: reqwest::Client::new(),
            timeout: Duration::from_secs(30),
        }
    }
}

impl HttpFetcher {
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl SourceFetcher for HttpFetcher {
    async fn fetch(&self, url: &str) -> Result<String> {
        match self
            .fetch_conditional(url, &FetchCondition::default())
            .await?
        {
            ConditionalFetchResult::Modified { body, .. } => Ok(body),
            ConditionalFetchResult::NotModified(_) => Err(CantoError::Config(format!(
                "Failed to fetch source from '{url}': unexpected HTTP 304 Not Modified"
            ))),
        }
    }

    async fn fetch_conditional(
        &self,
        url: &str,
        condition: &FetchCondition,
    ) -> Result<ConditionalFetchResult> {
        let mut req = self.client.get(url).timeout(self.timeout);
        if let Some(etag) = normalize_header_value(condition.etag.as_deref()) {
            req = req.header(IF_NONE_MATCH, etag);
        }
        if let Some(lm) = normalize_header_value(condition.last_modified.as_deref()) {
            req = req.header(IF_MODIFIED_SINCE, lm);
        }

        let response = req
            .send()
            .await
            .map_err(|e| CantoError::Config(format!("Failed to fetch source from '{url}': {e}")))?;

        let status = response.status();
        let resp_etag = extract_header(response.headers(), ETAG);
        let resp_lm = extract_header(response.headers(), LAST_MODIFIED);

        if status == StatusCode::NOT_MODIFIED {
            return Ok(ConditionalFetchResult::NotModified(HttpValidators {
                etag: resp_etag.or_else(|| condition.etag.clone()),
                last_modified: resp_lm.or_else(|| condition.last_modified.clone()),
            }));
        }

        if !status.is_success() {
            return Err(CantoError::Config(format!(
                "Failed to fetch source from '{url}': HTTP {status}"
            )));
        }

        let bytes = response
            .bytes()
            .await
            .map_err(|e| CantoError::Config(format!("Failed to read source from '{url}': {e}")))?;
        if bytes.len() as u64 > MAX_SOURCE_BYTES {
            return Err(CantoError::Config(format!(
                "Source from '{url}' exceeds {MAX_SOURCE_BYTES} bytes"
            )));
        }

        let body = String::from_utf8(bytes.to_vec()).map_err(|e| {
            CantoError::Config(format!("Source from '{url}' is not valid UTF-8: {e}"))
        })?;
        Ok(ConditionalFetchResult::Modified {
            body,
            validators: HttpValidators {
                etag: resp_etag,
                last_modified: resp_lm,
            },
        })
    }
}

fn normalize_header_value(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|v| !v.is_empty())
}

fn extract_header(
    headers: &reqwest::header::HeaderMap,
    name: reqwest::header::HeaderName,
) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[derive(Debug, Clone, PartialEq)]
pub enum RefreshOutcome {
    KeepCurrent,
    Apply { raw: Value, overlayed: Value },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupLoadSource {
    Live,
    CacheFallback,
    File,
}

impl StartupLoadSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::CacheFallback => "cache_fallback",
            Self::File => "file",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshStatus {
    Applied,
    NotModified,
    Unchanged,
    Failed,
}

impl RefreshStatus {
    pub fn is_success(self) -> bool {
        matches!(self, Self::Applied | Self::NotModified | Self::Unchanged)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::NotModified => "not_modified",
            Self::Unchanged => "unchanged",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RefreshReport {
    pub status: RefreshStatus,
    pub message: String,
    pub applied_overlay: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InitialConfigReport {
    pub overlayed: Value,
    pub load_source: StartupLoadSource,
    pub fallback_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCacheMeta {
    pub source_url: String,
    #[serde(flatten)]
    pub validators: HttpValidators,
    pub cached_at: String,
    pub last_applied_at: String,
}

pub fn source_cache_path(work_dir: &Path) -> PathBuf {
    work_dir.join(SOURCE_CACHE_FILE)
}

pub fn source_cache_meta_path(work_dir: &Path) -> PathBuf {
    work_dir.join(SOURCE_CACHE_META_FILE)
}

pub fn write_source_cache(cache_path: &Path, source: &Value) -> Result<()> {
    let mut formatted = serde_json::to_string_pretty(source)?;
    if !formatted.ends_with('\n') {
        formatted.push('\n');
    }
    atomic_write_json(cache_path, formatted.as_bytes())?;
    info!("Wrote last-good source cache to {}", cache_path.display());
    Ok(())
}

pub fn read_source_cache_meta(meta_path: &Path) -> Option<SourceCacheMeta> {
    let content = std::fs::read_to_string(meta_path).ok()?;
    serde_json::from_str(&content).ok()
}

pub fn write_source_cache_meta(meta_path: &Path, meta: &SourceCacheMeta) -> Result<()> {
    let mut formatted = serde_json::to_string_pretty(meta)?;
    if !formatted.ends_with('\n') {
        formatted.push('\n');
    }
    atomic_write_json(meta_path, formatted.as_bytes())?;
    Ok(())
}

fn atomic_write_json(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let next = path.with_extension("json.next");
    std::fs::write(&next, bytes)?;
    if let Err(e) = std::fs::rename(&next, path) {
        let _ = std::fs::remove_file(&next);
        return Err(CantoError::Io(e));
    }
    Ok(())
}

pub(crate) fn read_source_cache(cache_path: &Path) -> Option<Value> {
    let content = std::fs::read_to_string(cache_path).ok()?;
    parse_source_object(&content, &cache_path.display().to_string()).ok()
}

pub(crate) fn parse_source_object(content: &str, origin: &str) -> Result<Value> {
    let value: Value = serde_json::from_str(content).map_err(|e| {
        CantoError::Config(format!("Source config '{origin}' is not valid JSON: {e}"))
    })?;
    if !value.is_object() {
        return Err(CantoError::Config(format!(
            "Source config '{origin}' must be a JSON object"
        )));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::http::HeaderMap;
    use axum::response::IntoResponse;
    use axum::routing::get;
    use serde_json::json;
    use std::fs;
    use tokio::net::TcpListener;

    fn temp_cache(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "canto_source_{name}_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn test_parse_source_locator() {
        assert!(SourceLocator::parse("").is_err());
        let url = SourceLocator::parse("https://example.com/sub").unwrap();
        assert_eq!(url.kind(), SourceLocatorKind::Url);
        assert_eq!(url.kind().as_str(), "url");
        let file = SourceLocator::parse("/etc/sing-box/config.json").unwrap();
        assert_eq!(file.kind(), SourceLocatorKind::File);
        assert_eq!(file.kind().as_str(), "file");
    }

    #[test]
    fn test_parse_source_object_valid_and_invalid() {
        assert!(parse_source_object(r#"{"inbounds":[]}"#, "test").is_ok());
        assert!(parse_source_object(r#"[1, 2, 3]"#, "test").is_err());
        assert!(parse_source_object(r#"not json"#, "test").is_err());
    }

    #[test]
    fn test_write_source_cache_and_read_roundtrip() {
        let cache = temp_cache("roundtrip");
        let sample = json!({"outbounds":[{"tag":"direct","type":"direct"}]});
        write_source_cache(&cache, &sample).unwrap();

        let read = read_source_cache(&cache).unwrap();
        assert_eq!(read, sample);
        assert!(!cache.with_extension("json.next").exists());
        fs::remove_file(&cache).ok();
    }

    #[test]
    fn test_source_cache_meta_roundtrip_and_flat_json_shape() {
        let meta_path = temp_cache("meta");
        assert!(read_source_cache_meta(&meta_path).is_none());

        let meta = SourceCacheMeta {
            source_url: "https://example.com/sub/tok".to_string(),
            validators: HttpValidators {
                etag: Some("\"abc123\"".to_string()),
                last_modified: Some("Wed, 21 Oct 2015 07:28:00 GMT".to_string()),
            },
            cached_at: "2026-01-01T00:00:00Z".to_string(),
            last_applied_at: "2026-01-01T00:00:00Z".to_string(),
        };
        write_source_cache_meta(&meta_path, &meta).unwrap();
        let raw_json: Value =
            serde_json::from_str(&fs::read_to_string(&meta_path).unwrap()).unwrap();
        assert_eq!(raw_json["etag"], "\"abc123\"");
        assert_eq!(raw_json["last_modified"], "Wed, 21 Oct 2015 07:28:00 GMT");
        assert!(raw_json.get("validators").is_none());
        assert_eq!(read_source_cache_meta(&meta_path), Some(meta));
        assert!(!meta_path.with_extension("json.next").exists());
        fs::remove_file(&meta_path).ok();
    }

    #[tokio::test]
    async fn test_http_fetcher_conditional_etag_and_last_modified() {
        let etag_val = "\"v1-etag\"";
        let lm_val = "Wed, 21 Oct 2015 07:28:00 GMT";
        let app = Router::new()
            .route(
                "/source.json",
                get(move |headers: HeaderMap| async move {
                    if headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag_val) {
                        return (StatusCode::NOT_MODIFIED, [(ETAG, etag_val)], "").into_response();
                    }
                    if headers.get(IF_MODIFIED_SINCE).and_then(|v| v.to_str().ok()) == Some(lm_val)
                    {
                        return (StatusCode::NOT_MODIFIED, [(LAST_MODIFIED, lm_val)], "")
                            .into_response();
                    }
                    (
                        StatusCode::OK,
                        [(ETAG, etag_val), (LAST_MODIFIED, lm_val)],
                        r#"{"outbounds":[]}"#,
                    )
                        .into_response()
                }),
            )
            .route("/fail", get(|| async { (StatusCode::BAD_GATEWAY, "boom") }));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let fetcher = HttpFetcher::default();
        let url = format!("http://{addr}/source.json");

        let first = fetcher
            .fetch_conditional(&url, &FetchCondition::default())
            .await
            .unwrap();
        assert_eq!(
            first,
            ConditionalFetchResult::Modified {
                body: r#"{"outbounds":[]}"#.to_string(),
                validators: HttpValidators {
                    etag: Some(etag_val.to_string()),
                    last_modified: Some(lm_val.to_string()),
                },
            }
        );

        let not_mod_etag = fetcher
            .fetch_conditional(
                &url,
                &HttpValidators {
                    etag: Some(etag_val.to_string()),
                    last_modified: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            not_mod_etag,
            ConditionalFetchResult::NotModified(HttpValidators {
                etag: Some(etag_val.to_string()),
                last_modified: None,
            })
        );

        let not_mod_lm = fetcher
            .fetch_conditional(
                &url,
                &HttpValidators {
                    etag: None,
                    last_modified: Some(lm_val.to_string()),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            not_mod_lm,
            ConditionalFetchResult::NotModified(HttpValidators {
                etag: None,
                last_modified: Some(lm_val.to_string()),
            })
        );

        let err = fetcher
            .fetch_conditional(&format!("http://{addr}/fail"), &FetchCondition::default())
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("502"));

        server.abort();
    }
}
