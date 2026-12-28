use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tracing::{info, warn};

use crate::error::{CantoError, Result};
use crate::singbox::archive::TempFileGuard;
use crate::singbox::platform::expected_asset_name;
use crate::singbox::version::{SingBoxVersion, VersionSpec};

pub const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
pub const SINGBOX_REPO: &str = "SagerNet/sing-box";
pub const MAX_RELEASE_PAGES: u32 = 5;
pub const API_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
pub const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(30);
pub const DOWNLOAD_TOTAL_TIMEOUT: Duration = Duration::from_secs(240);
/// Hard upper bound for downloaded `.tar.gz` archives (128 MiB).
pub const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

static TEMP_ARCHIVE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRelease {
    pub version: SingBoxVersion,
    pub tag_name: String,
    pub target: String,
    pub asset_name: String,
    pub browser_download_url: String,
    pub sha256: String,
    pub size: Option<u64>,
}

/// Verified temporary `.tar.gz` archive guarded for automatic cleanup on drop.
#[derive(Debug)]
pub struct VerifiedArchive {
    guard: TempFileGuard,
    pub sha256: String,
    pub size: u64,
}

impl VerifiedArchive {
    pub fn path(&self) -> &Path {
        self.guard.path()
    }
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    size: Option<u64>,
}

/// Client for querying `SagerNet/sing-box` GitHub Releases and streaming SHA256-verified archives.
#[derive(Debug, Clone)]
pub struct GitHubReleaseClient {
    http: Client,
    api_base_url: String,
    max_archive_bytes: u64,
    total_timeout: Duration,
}

impl GitHubReleaseClient {
    pub fn new(api_base_url: Option<&str>) -> Result<Self> {
        let base = api_base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_GITHUB_API_BASE)
            .trim_end_matches('/')
            .to_string();

        let http = Client::builder()
            .user_agent(format!("canto/{}", env!("CARGO_PKG_VERSION")))
            .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
            .read_timeout(DOWNLOAD_READ_TIMEOUT)
            .build()
            .map_err(|e| CantoError::Config(format!("failed to build HTTP client: {e}")))?;

        Ok(Self {
            http,
            api_base_url: base,
            max_archive_bytes: MAX_ARCHIVE_BYTES,
            total_timeout: DOWNLOAD_TOTAL_TIMEOUT,
        })
    }

    pub fn with_max_archive_bytes(mut self, max_bytes: u64) -> Self {
        self.max_archive_bytes = max_bytes;
        self
    }

    pub fn with_total_timeout(mut self, timeout: Duration) -> Self {
        self.total_timeout = timeout;
        self
    }

    /// Resolves the matching GitHub Release metadata and validates mandatory SHA256 digest.
    pub async fn resolve_release(
        &self,
        spec: &VersionSpec,
        target_candidates: &[String],
    ) -> Result<ResolvedRelease> {
        if target_candidates.is_empty() {
            return Err(CantoError::Config(
                "no target platform candidates resolved for sing-box download".to_string(),
            ));
        }

        let (version, release) = match spec {
            VersionSpec::Latest => {
                let url = format!("{}/repos/{SINGBOX_REPO}/releases/latest", self.api_base_url);
                let rel: GitHubRelease = self.fetch_json(&url).await?;
                if rel.draft || rel.prerelease {
                    return Err(CantoError::Config(format!(
                        "GitHub latest release '{}' is draft or prerelease",
                        rel.tag_name
                    )));
                }
                let ver = SingBoxVersion::parse(&rel.tag_name).map_err(|e| {
                    CantoError::Config(format!(
                        "invalid version tag '{}' in GitHub latest release: {e}",
                        rel.tag_name
                    ))
                })?;
                if !spec.matches_release(&ver, rel.prerelease) {
                    return Err(CantoError::Config(format!(
                        "latest sing-box release {ver} does not satisfy version constraint '{spec}'"
                    )));
                }
                (ver, rel)
            }
            VersionSpec::Exact(expected) => {
                expected.ensure_min_supported()?;
                let url = format!(
                    "{}/repos/{SINGBOX_REPO}/releases/tags/v{expected}",
                    self.api_base_url
                );
                let rel: GitHubRelease = self.fetch_json(&url).await?;
                if rel.draft {
                    return Err(CantoError::Config(format!(
                        "sing-box release '{}' is a draft",
                        rel.tag_name
                    )));
                }
                let ver = SingBoxVersion::parse(&rel.tag_name).map_err(|e| {
                    CantoError::Config(format!(
                        "invalid version tag '{}' in GitHub release: {e}",
                        rel.tag_name
                    ))
                })?;
                if !spec.matches_release(&ver, rel.prerelease) {
                    return Err(CantoError::Config(format!(
                        "GitHub release tag '{}' does not match requested version '{expected}'",
                        rel.tag_name
                    )));
                }
                (ver, rel)
            }
            VersionSpec::MinorChannel { .. } => self.resolve_minor_channel(spec).await?,
        };

        self.select_verified_asset(version, release, target_candidates)
    }

    async fn resolve_minor_channel(
        &self,
        spec: &VersionSpec,
    ) -> Result<(SingBoxVersion, GitHubRelease)> {
        let VersionSpec::MinorChannel { major, minor } = *spec else {
            return Err(CantoError::Config(format!(
                "expected minor channel spec, got '{spec}'"
            )));
        };
        let mut best: Option<(SingBoxVersion, GitHubRelease)> = None;
        for page in 1..=MAX_RELEASE_PAGES {
            let url = format!(
                "{}/repos/{SINGBOX_REPO}/releases?per_page=100&page={page}",
                self.api_base_url
            );
            let releases: Vec<GitHubRelease> = self.fetch_json(&url).await?;
            let page_len = releases.len();
            let mut saw_channel_or_newer_stable = false;
            for rel in releases {
                if rel.draft || rel.prerelease {
                    continue;
                }
                let Ok(ver) = SingBoxVersion::parse(&rel.tag_name) else {
                    continue;
                };
                if !ver.is_prerelease() && (ver.major, ver.minor) >= (major, minor) {
                    saw_channel_or_newer_stable = true;
                }
                if !spec.matches_release(&ver, rel.prerelease) {
                    continue;
                }
                if best.as_ref().is_none_or(|(cur, _)| &ver > cur) {
                    best = Some((ver, rel));
                }
            }
            if page_len < 100 || (best.is_some() && !saw_channel_or_newer_stable) {
                break;
            }
        }
        best.ok_or_else(|| {
            CantoError::NotFound(format!(
                "no stable sing-box release matching '{spec}' found in {SINGBOX_REPO} (searched {MAX_RELEASE_PAGES} pages)"
            ))
        })
    }

    fn select_verified_asset(
        &self,
        version: SingBoxVersion,
        release: GitHubRelease,
        target_candidates: &[String],
    ) -> Result<ResolvedRelease> {
        let mut matched: Option<(String, &GitHubAsset)> = None;
        for target in target_candidates {
            let expected = expected_asset_name(&version, target);
            if let Some(asset) = release.assets.iter().find(|a| a.name == expected) {
                matched = Some((target.clone(), asset));
                break;
            }
        }
        let Some((target, asset)) = matched else {
            return Err(CantoError::NotFound(format!(
                "release '{}' has no asset matching candidates {:?}",
                release.tag_name, target_candidates
            )));
        };

        let sha256 = parse_sha256_digest(asset.digest.as_deref(), &asset.name)?;
        validate_asset_download_url(&asset.browser_download_url, &asset.name)?;
        if let Some(size) = asset.size
            && size > self.max_archive_bytes
        {
            return Err(CantoError::Config(format!(
                "release asset '{}' size ({size} bytes) exceeds {}-byte limit",
                asset.name, self.max_archive_bytes
            )));
        }

        Ok(ResolvedRelease {
            version,
            tag_name: release.tag_name,
            target,
            asset_name: asset.name.clone(),
            browser_download_url: asset.browser_download_url.clone(),
            sha256,
            size: asset.size,
        })
    }

    async fn fetch_json<T: for<'de> Deserialize<'de>>(&self, url: &str) -> Result<T> {
        let response = self
            .http
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .timeout(API_REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|e| CantoError::Config(format!("GitHub API request failed ({url}): {e}")))?;

        let status = response.status();
        if !status.is_success() {
            return Err(CantoError::Config(format!(
                "GitHub API request failed ({url}): HTTP {status}"
            )));
        }
        let bytes = response.bytes().await.map_err(|e| {
            CantoError::Config(format!("failed to read GitHub API response ({url}): {e}"))
        })?;
        serde_json::from_slice::<T>(&bytes).map_err(|e| {
            CantoError::Config(format!("failed to parse GitHub API response ({url}): {e}"))
        })
    }

    /// Streams the release archive to `std::env::temp_dir()`, trying configured mirrors in order
    /// before falling back once to the official `browser_download_url`. Verifies SHA256 before
    /// returning so unverified bytes never reach gzip/tar extraction.
    pub async fn download_verified_archive(
        &self,
        release: &ResolvedRelease,
        mirrors: &[String],
    ) -> Result<VerifiedArchive> {
        let urls = build_download_urls(mirrors, &release.browser_download_url);
        let temp_path = unique_temp_archive_path(&release.asset_name);
        let guard = TempFileGuard::new(temp_path);

        let download_fut = async {
            let mut errors = Vec::new();
            for url in urls {
                info!("Downloading sing-box archive from {url}");
                match self
                    .stream_and_verify(&url, guard.path(), &release.sha256)
                    .await
                {
                    Ok(size) => {
                        return Ok(VerifiedArchive {
                            guard,
                            sha256: release.sha256.clone(),
                            size,
                        });
                    }
                    Err(e) => {
                        warn!("Download attempt failed for {url}: {e}");
                        let _ = std::fs::remove_file(guard.path());
                        errors.push(format!("{url}: {e}"));
                    }
                }
            }
            Err(CantoError::Config(format!(
                "failed to download verified sing-box archive '{}' from all candidates: {}",
                release.asset_name,
                errors.join("; ")
            )))
        };

        tokio::time::timeout(self.total_timeout, download_fut)
            .await
            .map_err(|_| {
                CantoError::Config(format!(
                    "sing-box archive download timed out after {}s",
                    self.total_timeout.as_secs()
                ))
            })?
    }

    async fn stream_and_verify(
        &self,
        url: &str,
        dest: &Path,
        expected_sha256: &str,
    ) -> Result<u64> {
        let mut response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| CantoError::Config(format!("HTTP request error: {e}")))?;

        let status = response.status();
        if !status.is_success() {
            return Err(CantoError::Config(format!("HTTP {status}")));
        }

        if let Some(len) = response.content_length()
            && len > self.max_archive_bytes
        {
            return Err(CantoError::Config(format!(
                "content-length {len} exceeds {}-byte limit",
                self.max_archive_bytes
            )));
        }

        let mut opts = OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(dest)?;
        let mut hasher = Sha256::new();
        let mut total: u64 = 0;

        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| CantoError::Config(format!("stream read error: {e}")))?
        {
            total = total.saturating_add(chunk.len() as u64);
            if total > self.max_archive_bytes {
                return Err(CantoError::Config(format!(
                    "download stream exceeded {}-byte limit",
                    self.max_archive_bytes
                )));
            }
            file.write_all(&chunk)?;
            hasher.update(&chunk);
        }

        file.flush()?;
        drop(file);

        let actual = encode_hex_lower(&hasher.finalize());
        if actual != expected_sha256 {
            return Err(CantoError::Config(format!(
                "SHA256 mismatch (expected {expected_sha256}, got {actual})"
            )));
        }
        Ok(total)
    }
}

/// Builds ordered download URLs: each configured mirror prefix followed by one direct fallback.
pub fn build_download_urls(mirrors: &[String], official_url: &str) -> Vec<String> {
    let mut urls = Vec::with_capacity(mirrors.len() + 1);
    for mirror in mirrors {
        let trimmed = mirror.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            let candidate = format!("{trimmed}/{official_url}");
            if !urls.contains(&candidate) {
                urls.push(candidate);
            }
        }
    }
    let official = official_url.to_string();
    if !urls.contains(&official) {
        urls.push(official);
    }
    urls
}

/// Parses GitHub's `assets[].digest` (`sha256:<64 hex chars>`). Missing or invalid digests
/// are always rejected.
pub fn parse_sha256_digest(digest: Option<&str>, asset_name: &str) -> Result<String> {
    let Some(raw) = digest.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(CantoError::Config(format!(
            "release asset '{asset_name}' is missing required sha256 digest in GitHub Releases API"
        )));
    };
    let Some(hex) = raw.strip_prefix("sha256:") else {
        return Err(CantoError::Config(format!(
            "release asset '{asset_name}' digest must start with 'sha256:' (got '{raw}')"
        )));
    };
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CantoError::Config(format!(
            "release asset '{asset_name}' has invalid sha256 digest length or characters: '{raw}'"
        )));
    }
    Ok(hex.to_ascii_lowercase())
}

fn validate_asset_download_url(url: &str, asset_name: &str) -> Result<()> {
    let parsed = reqwest::Url::parse(url).map_err(|e| {
        CantoError::Config(format!(
            "release asset '{asset_name}' has invalid browser_download_url '{url}': {e}"
        ))
    })?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(CantoError::Config(format!(
            "release asset '{asset_name}' browser_download_url must use http:// or https://: '{url}'"
        )));
    }
    Ok(())
}

fn unique_temp_archive_path(asset_name: &str) -> PathBuf {
    let seq = TEMP_ARCHIVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let safe_name = asset_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    std::env::temp_dir().join(format!("canto-dl-{}-{seq}-{safe_name}", std::process::id()))
}

pub fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_download_urls_and_digest_validation() {
        let official = "https://github.com/SagerNet/sing-box/releases/download/v1.14.9/sing-box-1.14.9-linux-amd64-musl.tar.gz";
        let mirrors = vec![
            "https://mirror-1.example/".to_string(),
            "https://mirror-2.example".to_string(),
            "https://mirror-1.example".to_string(),
        ];
        assert_eq!(
            build_download_urls(&mirrors, official),
            vec![
                format!("https://mirror-1.example/{official}"),
                format!("https://mirror-2.example/{official}"),
                official.to_string(),
            ]
        );

        let valid = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_sha256_digest(Some(valid), "a.tar.gz").unwrap(),
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        );
        assert!(parse_sha256_digest(None, "a.tar.gz").is_err());
        assert!(parse_sha256_digest(Some("md5:abc"), "a.tar.gz").is_err());
        assert!(parse_sha256_digest(Some("sha256:1234"), "a.tar.gz").is_err());
    }
}
