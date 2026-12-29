pub mod archive;
pub mod github;
pub mod ops;
pub mod platform;
pub mod version;

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use tracing::{info, warn};

use crate::error::{CantoError, Result};

pub use archive::{
    MAX_EXTRACTED_BINARY_BYTES, TempFileGuard, extract_sing_box_binary,
    extract_sing_box_binary_guarded,
};
pub use github::{
    DEFAULT_GITHUB_API_BASE, DOWNLOAD_CONNECT_TIMEOUT, DOWNLOAD_READ_TIMEOUT,
    DOWNLOAD_TOTAL_TIMEOUT, GitHubReleaseClient, MAX_ARCHIVE_BYTES, ResolvedRelease,
    VerifiedArchive, build_download_urls, encode_hex_lower, parse_sha256_digest,
};
pub use ops::{
    SingBoxCheckReport, SingBoxInstallOutcome, SingBoxRollbackOutcome, StageOutcome, StagedSingBox,
    StandbyInstallRequest, bootstrap_if_missing, check_sing_box, install_offline, install_standby,
    probe_version_label, read_config_fingerprint, resolve_version_spec, rollback_offline,
    run_sing_box_check, stage_release_binary, verify_staged_binary,
};
pub use platform::{
    detect_asset_targets, expected_asset_name, resolve_display_target, targets_for_platform,
    validate_target_override,
};
pub use version::{
    BinaryProbe, MIN_SINGBOX_VERSION, SingBoxVersion, VersionSpec, parse_version_output,
};

pub const SING_BOX_META_FILE: &str = "sing-box.meta.json";

/// Resolved ownership paths for the gateway **sing-box binary**.
///
/// Explicit paths containing a separator (e.g. `/usr/bin/sing-box`) are managed in place;
/// bare command names (default `"sing-box"`) use `work_dir/bin/sing-box` and fall back to
/// `$PATH` at runtime when the managed copy does not yet exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingBoxBinaryPaths {
    configured: PathBuf,
    managed_path: PathBuf,
    is_explicit: bool,
}

impl SingBoxBinaryPaths {
    pub fn configured(&self) -> &Path {
        &self.configured
    }

    pub fn managed_path(&self) -> &Path {
        &self.managed_path
    }

    pub fn is_explicit(&self) -> bool {
        self.is_explicit
    }

    /// Returns the path that should actually be executed or validated right now.
    pub fn effective_binary(&self) -> PathBuf {
        if self.is_explicit || self.managed_path.is_file() {
            self.managed_path.clone()
        } else {
            self.configured.clone()
        }
    }

    /// Returns `true` if the active binary is owned by canto (explicit path or `work_dir/bin/sing-box`).
    pub fn is_using_managed(&self) -> bool {
        self.is_explicit || self.managed_path.is_file()
    }

    /// Returns a human-readable path string, resolving bare `$PATH` commands when possible.
    pub fn display_effective_binary(&self) -> String {
        if self.is_using_managed() {
            return self.managed_path.display().to_string();
        }
        find_in_path(&self.configured)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| self.configured.display().to_string())
    }

    pub fn staging_path(&self) -> Result<PathBuf> {
        sibling_with_suffix(&self.managed_path, ".next")
    }

    pub fn backup_path(&self) -> Result<PathBuf> {
        sibling_with_suffix(&self.managed_path, ".prev")
    }

    pub fn rollback_old_path(&self) -> Result<PathBuf> {
        sibling_with_suffix(&self.managed_path, ".rollback-old")
    }
}

pub fn resolve_binary_paths(configured: &Path, work_dir: &Path) -> SingBoxBinaryPaths {
    let raw = configured.to_string_lossy();
    let has_separator =
        raw.contains('/') || raw.contains('\\') || configured.components().count() > 1;
    let is_explicit = has_separator
        && !matches!(
            configured.components().next(),
            Some(Component::Normal(_)) if configured.components().count() == 1
        );
    let managed_path = if is_explicit {
        configured.to_path_buf()
    } else {
        work_dir.join("bin").join("sing-box")
    };
    SingBoxBinaryPaths {
        configured: configured.to_path_buf(),
        managed_path,
        is_explicit,
    }
}

fn sibling_with_suffix(path: &Path, suffix: &str) -> Result<PathBuf> {
    let filename = path.file_name().ok_or_else(|| {
        CantoError::Config(format!(
            "sing-box binary path has no filename component: '{}'",
            path.display()
        ))
    })?;
    let mut name = OsString::from(filename);
    name.push(suffix);
    Ok(path.with_file_name(name))
}

fn find_in_path(name: &Path) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub(crate) fn run_command_output_retry_busy(
    cmd: &mut std::process::Command,
) -> std::io::Result<std::process::Output> {
    const MAX_RETRIES: usize = 5;
    let mut attempt = 0;
    loop {
        match cmd.output() {
            Ok(out) => return Ok(out),
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt < MAX_RETRIES =>
            {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Runs `<binary> version` and parses the output line and optional SemVer version.
pub fn probe_binary_version(binary: &Path) -> Result<BinaryProbe> {
    let mut cmd = std::process::Command::new(binary);
    cmd.arg("version");
    let output = run_command_output_retry_busy(&mut cmd).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CantoError::SingBoxNotFound(binary.to_path_buf())
        } else {
            CantoError::Process(format!(
                "failed to execute sing-box binary '{}': {e}",
                binary.display()
            ))
        }
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(CantoError::Process(format!(
            "sing-box binary '{}' returned error status: {stderr}",
            binary.display()
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_version_output(&stdout))
}

/// Best-effort probe returning `None` if the binary is absent or fails to execute.
pub fn probe_optional_binary(binary: &Path) -> Option<BinaryProbe> {
    if !binary.is_file() {
        return None;
    }
    probe_binary_version(binary).ok()
}

/// Warns without blocking startup when an existing binary is `< 1.14.0` or reports a custom string.
pub fn warn_if_legacy_version(binary: &Path, probe: &BinaryProbe) {
    match &probe.parsed_version {
        Some(ver) if ver < &MIN_SINGBOX_VERSION => {
            warn!(
                "Existing sing-box binary '{}' is version {ver}, below recommended {MIN_SINGBOX_VERSION}+; compatibility will be determined by `sing-box check`",
                binary.display()
            );
        }
        Some(ver) => {
            info!("Found sing-box: {} (version {ver})", probe.first_line);
        }
        None => {
            warn!(
                "Could not parse SemVer from sing-box binary '{}' ('{}'); compatibility will be determined by `sing-box check`",
                binary.display(),
                probe.first_line
            );
        }
    }
}

/// Low-frequency metadata persisted in `work_dir/sing-box.meta.json` only when the
/// managed binary actually changes (install, bootstrap, applied update, or rollback).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingBoxMeta {
    pub binary_path: String,
    pub version: String,
    pub asset_target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub installed_at: String,
    pub last_operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_asset_target: Option<String>,
}

pub fn sing_box_meta_path(work_dir: &Path) -> PathBuf {
    work_dir.join(SING_BOX_META_FILE)
}

pub fn read_sing_box_meta(meta_path: &Path) -> Option<SingBoxMeta> {
    let text = fs::read_to_string(meta_path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_sing_box_meta(meta_path: &Path, meta: &SingBoxMeta) -> Result<()> {
    if let Some(parent) = meta_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut formatted = serde_json::to_string_pretty(meta)?;
    if !formatted.ends_with('\n') {
        formatted.push('\n');
    }
    let tmp_path = sibling_with_suffix(meta_path, ".next")?;
    let mut guard = TempFileGuard::new(tmp_path.clone());
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp_path)?;
    file.write_all(formatted.as_bytes())?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp_path, meta_path)?;
    guard.disarm();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_binary_path_ownership_and_siblings() {
        let work_dir = Path::new("/etc/canto/run");
        let bare = resolve_binary_paths(Path::new("sing-box"), work_dir);
        assert!(!bare.is_explicit());
        assert_eq!(
            bare.managed_path(),
            Path::new("/etc/canto/run/bin/sing-box")
        );
        assert_eq!(bare.effective_binary(), Path::new("sing-box"));
        assert_eq!(
            bare.staging_path().unwrap(),
            Path::new("/etc/canto/run/bin/sing-box.next")
        );
        assert_eq!(
            bare.backup_path().unwrap(),
            Path::new("/etc/canto/run/bin/sing-box.prev")
        );
        assert_eq!(
            bare.rollback_old_path().unwrap(),
            Path::new("/etc/canto/run/bin/sing-box.rollback-old")
        );

        let explicit = resolve_binary_paths(Path::new("/usr/bin/sing-box"), work_dir);
        assert!(explicit.is_explicit());
        assert_eq!(explicit.managed_path(), Path::new("/usr/bin/sing-box"));
        assert_eq!(explicit.effective_binary(), Path::new("/usr/bin/sing-box"));
        assert_eq!(
            explicit.staging_path().unwrap(),
            Path::new("/usr/bin/sing-box.next")
        );
        assert_eq!(
            explicit.backup_path().unwrap(),
            Path::new("/usr/bin/sing-box.prev")
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_probe_binary_permission_denied_is_not_mapped_to_not_found() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "canto_probe_perm_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sing-box");
        fs::write(&file, "#!/bin/sh\necho ok\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();

        let err = probe_binary_version(&file).unwrap_err();
        assert!(matches!(err, CantoError::Process(_)), "{err:?}");

        let missing_err = probe_binary_version(&dir.join("missing")).unwrap_err();
        assert!(
            matches!(missing_err, CantoError::SingBoxNotFound(_)),
            "{missing_err:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
