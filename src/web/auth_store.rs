use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::config::WebSettings;
use crate::error::{CantoError, Result};
use crate::time::{now_rfc3339, now_unix_secs};

pub const AUTH_FILE: &str = "auth.json";
const AUTH_TMP_FILE: &str = ".auth.json.next";
pub const MIN_PASSWORD_LEN: usize = 8;
pub const COOKIE_MAX_AGE_SECS: u64 = 30 * 24 * 3600;
const AUTH_FILE_VERSION: u32 = 1;
const COOKIE_VERSION: &str = "v1";

pub fn auth_file_path(work_dir: &Path) -> PathBuf {
    work_dir.join(AUTH_FILE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasswordSource {
    Env,
    AuthFile,
    BootstrapConfig,
    Unset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthCapabilities {
    pub password_configured: bool,
    pub setup_required: bool,
    pub password_env_locked: bool,
    pub password_source: PasswordSource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AuthFile {
    version: u32,
    salt: String,
    password_hash: String,
    session_secret: String,
    updated_at: String,
}

struct ActiveAuthState {
    source: PasswordSource,
    salt: Vec<u8>,
    password_hash: Vec<u8>,
    session_secret: Vec<u8>,
}

impl ActiveAuthState {
    fn unconfigured() -> Self {
        Self {
            source: PasswordSource::Unset,
            salt: Vec::new(),
            password_hash: Vec::new(),
            session_secret: Vec::new(),
        }
    }
}

/// Manages administrator credentials persisted in `work_dir/auth.json` (mode `0600`),
/// RFC 2104 HMAC-SHA256 session cookie signing, 3-tier password resolution
/// (`CANTO_ADMIN_TOKEN` > `work_dir/auth.json` > `canto.toml [web].admin_token`),
/// and private-network-only initial password setup in gateway mode.
pub struct AuthStore {
    work_dir: PathBuf,
    gateway_enabled: bool,
    state: Mutex<ActiveAuthState>,
}

impl std::fmt::Debug for AuthStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let caps = self.capabilities();
        f.debug_struct("AuthStore")
            .field("work_dir", &self.work_dir)
            .field("gateway_enabled", &self.gateway_enabled)
            .field("capabilities", &caps)
            .finish()
    }
}

impl AuthStore {
    pub fn load(work_dir: PathBuf, settings: &WebSettings) -> Self {
        let disk_file = read_auth_file(&auth_file_path(&work_dir));
        let active = build_initial_state(settings, disk_file);
        Self {
            work_dir,
            gateway_enabled: settings.gateway,
            state: Mutex::new(active),
        }
    }

    pub fn capabilities(&self) -> AuthCapabilities {
        let state = lock_unpoisoned(&self.state);
        let password_configured = state.source != PasswordSource::Unset;
        let setup_required = self.gateway_enabled && !password_configured;
        let password_env_locked = state.source == PasswordSource::Env;
        AuthCapabilities {
            password_configured,
            setup_required,
            password_env_locked,
            password_source: state.source,
        }
    }

    pub fn password_env_locked(&self) -> bool {
        lock_unpoisoned(&self.state).source == PasswordSource::Env
    }

    pub fn is_password_configured(&self) -> bool {
        lock_unpoisoned(&self.state).source != PasswordSource::Unset
    }

    pub fn verify_password(&self, candidate: &str) -> bool {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            return false;
        }
        let state = lock_unpoisoned(&self.state);
        if state.source == PasswordSource::Unset {
            return false;
        }
        let digest = salted_sha256(&state.salt, trimmed.as_bytes());
        constant_time_eq(&digest, &state.password_hash)
    }

    pub fn issue_session_cookie(&self) -> Option<String> {
        let state = lock_unpoisoned(&self.state);
        if state.source == PasswordSource::Unset {
            return None;
        }
        let expires_at = now_unix_secs().saturating_add(COOKIE_MAX_AGE_SECS);
        Some(sign_cookie_value(&state, expires_at))
    }

    pub fn verify_session_cookie(&self, cookie_value: &str) -> bool {
        let state = lock_unpoisoned(&self.state);
        if state.source == PasswordSource::Unset {
            return false;
        }
        let mut parts = cookie_value.split('.');
        let (Some(ver), Some(exp_str), Some(sig_hex), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        if ver != COOKIE_VERSION {
            return false;
        }
        let Ok(expires_at) = exp_str.parse::<u64>() else {
            return false;
        };
        if now_unix_secs() > expires_at {
            return false;
        }
        let Ok(provided_sig) = decode_hex(sig_hex) else {
            return false;
        };
        let payload = format!("{COOKIE_VERSION}.{expires_at}");
        let key = hmac_sha256(&state.session_secret, &state.password_hash);
        let expected_sig = hmac_sha256(&key, payload.as_bytes());
        constant_time_eq(&provided_sig, &expected_sig)
    }

    pub fn setup_initial_password(
        &self,
        peer_ip: Option<IpAddr>,
        password: &str,
    ) -> Result<String> {
        if !self.gateway_enabled {
            return Err(CantoError::Forbidden(
                "Initial password setup is only available when [web].gateway is enabled"
                    .to_string(),
            ));
        }
        let Some(ip) = peer_ip else {
            return Err(CantoError::Forbidden(
                "Initial password setup requires a verifiable private network client IP"
                    .to_string(),
            ));
        };
        if !is_private_client_ip(ip) {
            return Err(CantoError::Forbidden(format!(
                "Initial password setup is restricted to private network clients (got {ip})"
            )));
        }
        let mut state = lock_unpoisoned(&self.state);
        if state.source != PasswordSource::Unset {
            return Err(CantoError::Conflict(
                "Admin password is already configured".to_string(),
            ));
        }
        let normalized = validate_new_password(password)?;

        let next = persist_new_auth_file(&self.work_dir, &normalized)?;
        *state = next;
        let expires_at = now_unix_secs().saturating_add(COOKIE_MAX_AGE_SECS);
        Ok(sign_cookie_value(&state, expires_at))
    }

    pub fn change_password(&self, current: &str, new_password: &str) -> Result<String> {
        let mut state = lock_unpoisoned(&self.state);
        if state.source == PasswordSource::Env {
            return Err(CantoError::Conflict(
                "Admin password is locked by CANTO_ADMIN_TOKEN environment variable".to_string(),
            ));
        }
        if state.source == PasswordSource::Unset {
            return Err(CantoError::Conflict(
                "Admin password is not configured yet; use initial setup first".to_string(),
            ));
        }
        let current_trimmed = current.trim();
        let current_digest = salted_sha256(&state.salt, current_trimmed.as_bytes());
        if current_trimmed.is_empty() || !constant_time_eq(&current_digest, &state.password_hash) {
            return Err(CantoError::InvalidInput(
                "Current admin password is incorrect".to_string(),
            ));
        }
        let normalized = validate_new_password(new_password)?;
        let next = persist_new_auth_file(&self.work_dir, &normalized)?;
        *state = next;
        let expires_at = now_unix_secs().saturating_add(COOKIE_MAX_AGE_SECS);
        Ok(sign_cookie_value(&state, expires_at))
    }
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn is_private_client_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            v6.is_loopback() || (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

/// Computes RFC 2104 HMAC-SHA256 without extra crate dependencies.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut padded_key = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        padded_key[..digest.len()].copy_from_slice(&digest);
    } else {
        padded_key[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= padded_key[i];
        opad[i] ^= padded_key[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

fn salted_sha256(salt: &[u8], password: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(salt);
    hasher.update(b":");
    hasher.update(password);
    let mut out = [0u8; 32];
    out.copy_from_slice(&hasher.finalize());
    out
}

fn sign_cookie_value(state: &ActiveAuthState, expires_at: u64) -> String {
    let payload = format!("{COOKIE_VERSION}.{expires_at}");
    let key = hmac_sha256(&state.session_secret, &state.password_hash);
    let sig = hmac_sha256(&key, payload.as_bytes());
    format!("{payload}.{}", encode_hex(&sig))
}

fn validate_new_password(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() < MIN_PASSWORD_LEN {
        return Err(CantoError::InvalidInput(format!(
            "Admin password must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn build_initial_state(settings: &WebSettings, disk_file: Option<AuthFile>) -> ActiveAuthState {
    let env_or_toml = settings.admin_token.trim();
    if settings.admin_token_from_env && !env_or_toml.is_empty() {
        let Ok(salt) = random_bytes::<16>() else {
            tracing::error!("OS CSPRNG unavailable while initializing env admin auth state");
            return ActiveAuthState::unconfigured();
        };
        let password_hash = salted_sha256(&salt, env_or_toml.as_bytes()).to_vec();
        let session_secret = match disk_file
            .as_ref()
            .and_then(|f| decode_hex(&f.session_secret).ok())
            .filter(|b| b.len() >= 16)
        {
            Some(existing) => existing,
            None => match random_bytes::<32>() {
                Ok(bytes) => bytes.to_vec(),
                Err(err) => {
                    tracing::error!("{err}; refusing weak session secret");
                    return ActiveAuthState::unconfigured();
                }
            },
        };
        return ActiveAuthState {
            source: PasswordSource::Env,
            salt: salt.to_vec(),
            password_hash,
            session_secret,
        };
    }

    if let Some(file) = disk_file
        && let (Ok(salt), Ok(password_hash), Ok(session_secret)) = (
            decode_hex(&file.salt),
            decode_hex(&file.password_hash),
            decode_hex(&file.session_secret),
        )
        && !salt.is_empty()
        && password_hash.len() == 32
        && session_secret.len() >= 16
    {
        return ActiveAuthState {
            source: PasswordSource::AuthFile,
            salt,
            password_hash,
            session_secret,
        };
    }

    if !env_or_toml.is_empty() {
        let (Ok(salt), Ok(session_secret)) = (random_bytes::<16>(), random_bytes::<32>()) else {
            tracing::error!("OS CSPRNG unavailable while initializing bootstrap admin auth state");
            return ActiveAuthState::unconfigured();
        };
        let password_hash = salted_sha256(&salt, env_or_toml.as_bytes()).to_vec();
        return ActiveAuthState {
            source: PasswordSource::BootstrapConfig,
            salt: salt.to_vec(),
            password_hash,
            session_secret: session_secret.to_vec(),
        };
    }

    match random_bytes::<32>() {
        Ok(bytes) => ActiveAuthState {
            source: PasswordSource::Unset,
            salt: Vec::new(),
            password_hash: Vec::new(),
            session_secret: bytes.to_vec(),
        },
        Err(err) => {
            tracing::error!("{err}; starting with empty session secret");
            ActiveAuthState::unconfigured()
        }
    }
}

fn read_auth_file(path: &Path) -> Option<AuthFile> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::warn!("Failed to read auth store '{}': {err}", path.display());
            return None;
        }
    };
    match serde_json::from_str::<AuthFile>(&text) {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            tracing::warn!("Failed to parse auth store '{}': {err}", path.display());
            None
        }
    }
}

fn persist_new_auth_file(work_dir: &Path, password: &str) -> Result<ActiveAuthState> {
    fs::create_dir_all(work_dir)?;
    let salt = random_bytes::<16>()?.to_vec();
    let password_hash = salted_sha256(&salt, password.as_bytes()).to_vec();
    let session_secret = random_bytes::<32>()?.to_vec();

    let file_data = AuthFile {
        version: AUTH_FILE_VERSION,
        salt: encode_hex(&salt),
        password_hash: encode_hex(&password_hash),
        session_secret: encode_hex(&session_secret),
        updated_at: now_rfc3339(),
    };

    let mut payload = serde_json::to_string_pretty(&file_data)?;
    payload.push('\n');

    let tmp_path = work_dir.join(AUTH_TMP_FILE);
    let target_path = auth_file_path(work_dir);

    let write_res = (|| -> Result<()> {
        let mut opts = OpenOptions::new();
        opts.create(true).truncate(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(payload.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, &target_path)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(ActiveAuthState {
        source: PasswordSource::AuthFile,
        salt,
        password_hash,
        session_secret,
    })
}

fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf)
        .map_err(|err| CantoError::Web(format!("OS CSPRNG unavailable: {err}")))?;
    Ok(buf)
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(raw: &str) -> std::result::Result<Vec<u8>, ()> {
    let bytes = raw.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err(());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(chunk[0])?;
        let lo = hex_nibble(chunk[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> std::result::Result<u8, ()> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(()),
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "canto_auth_store_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_hmac_sha256_rfc4231_vector_2() {
        let key = b"Jefe";
        let data = b"what do ya want for nothing?";
        let mac = hmac_sha256(key, data);
        assert_eq!(
            encode_hex(&mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn test_is_private_client_ip_including_v4_mapped_v6() {
        let private_cases: Vec<IpAddr> = vec![
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
            IpAddr::V4(Ipv4Addr::new(172, 16, 1, 2)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            "::ffff:192.168.1.50".parse().unwrap(),
            "::ffff:127.0.0.1".parse().unwrap(),
            "fd00::1".parse().unwrap(),
            "fe80::1".parse().unwrap(),
        ];
        for ip in private_cases {
            assert!(is_private_client_ip(ip), "expected private: {ip}");
        }

        let public_cases: Vec<IpAddr> = vec![
            IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
            IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 10, 20)),
            "::ffff:8.8.8.8".parse().unwrap(),
            "2001:4860:4860::8888".parse().unwrap(),
        ];
        for ip in public_cases {
            assert!(!is_private_client_ip(ip), "expected public: {ip}");
        }
    }

    #[test]
    fn test_setup_persists_0600_no_plaintext_and_rotates_on_change() {
        let dir = temp_dir("setup_rotate");
        let gw_settings = WebSettings {
            enabled: true,
            studio: false,
            gateway: true,
            ..WebSettings::default()
        };
        let store = AuthStore::load(dir.clone(), &gw_settings);
        let caps = store.capabilities();
        assert!(!caps.password_configured);
        assert!(caps.setup_required);
        assert!(!caps.password_env_locked);

        // Public IP and missing IP rejected.
        assert!(matches!(
            store.setup_initial_password(Some("8.8.8.8".parse().unwrap()), "strongpass1"),
            Err(CantoError::Forbidden(_))
        ));
        assert!(matches!(
            store.setup_initial_password(None, "strongpass1"),
            Err(CantoError::Forbidden(_))
        ));

        // Short password rejected.
        assert!(matches!(
            store.setup_initial_password(Some("192.168.1.2".parse().unwrap()), "short"),
            Err(CantoError::InvalidInput(_))
        ));

        // Private IP setup succeeds.
        let cookie1 = store
            .setup_initial_password(Some("::ffff:192.168.1.2".parse().unwrap()), "strongpass1")
            .unwrap();
        assert!(!cookie1.contains("strongpass1"));
        assert!(store.verify_password("strongpass1"));
        assert!(store.verify_session_cookie(&cookie1));
        assert!(!store.capabilities().setup_required);

        // Second setup fails with Conflict.
        assert!(matches!(
            store.setup_initial_password(Some("127.0.0.1".parse().unwrap()), "anotherpass"),
            Err(CantoError::Conflict(_))
        ));

        // File mode is 0600 and contains zero plaintext password.
        let auth_path = auth_file_path(&dir);
        let disk_text = fs::read_to_string(&auth_path).unwrap();
        assert!(!disk_text.contains("strongpass1"), "{disk_text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&auth_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Wrong current password rejected.
        assert!(matches!(
            store.change_password("wrongpass", "newstrong2"),
            Err(CantoError::InvalidInput(_))
        ));

        // Change password rotates session_secret and invalidates old cookie immediately.
        let cookie2 = store.change_password("strongpass1", "newstrong2").unwrap();
        assert!(!store.verify_session_cookie(&cookie1));
        assert!(store.verify_session_cookie(&cookie2));
        assert!(!store.verify_password("strongpass1"));
        assert!(store.verify_password("newstrong2"));

        // Reloading from disk preserves new password and rejects old cookie.
        let reloaded = AuthStore::load(dir.clone(), &gw_settings);
        assert!(reloaded.verify_password("newstrong2"));
        assert!(reloaded.verify_session_cookie(&cookie2));
        assert!(!reloaded.verify_session_cookie(&cookie1));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_three_tier_password_priority_and_pure_studio_rejects_setup() {
        let dir = temp_dir("priority");

        // Pure Web Studio rejects empty password setup even from loopback.
        let studio_settings = WebSettings {
            enabled: true,
            studio: true,
            gateway: false,
            ..WebSettings::default()
        };
        let studio_store = AuthStore::load(dir.clone(), &studio_settings);
        assert!(!studio_store.capabilities().setup_required);
        assert!(matches!(
            studio_store.setup_initial_password(Some("127.0.0.1".parse().unwrap()), "strongpass1"),
            Err(CantoError::Forbidden(_))
        ));

        // Tier 3: canto.toml [web].admin_token.
        let toml_settings = WebSettings {
            enabled: true,
            studio: false,
            gateway: true,
            admin_token: "toml-password".to_string(),
            admin_token_from_env: false,
            ..WebSettings::default()
        };
        let toml_store = AuthStore::load(dir.clone(), &toml_settings);
        assert_eq!(
            toml_store.capabilities().password_source,
            PasswordSource::BootstrapConfig
        );
        assert!(toml_store.verify_password("toml-password"));

        // Tier 2: auth.json overrides canto.toml [web].admin_token.
        persist_new_auth_file(&dir, "file-password").unwrap();
        let file_store = AuthStore::load(dir.clone(), &toml_settings);
        assert_eq!(
            file_store.capabilities().password_source,
            PasswordSource::AuthFile
        );
        assert!(file_store.verify_password("file-password"));
        assert!(!file_store.verify_password("toml-password"));

        // Tier 1: CANTO_ADMIN_TOKEN overrides auth.json and locks password changes.
        let env_settings = WebSettings {
            enabled: true,
            studio: false,
            gateway: true,
            admin_token: "env-password".to_string(),
            admin_token_from_env: true,
            ..WebSettings::default()
        };
        let env_store = AuthStore::load(dir.clone(), &env_settings);
        assert_eq!(
            env_store.capabilities().password_source,
            PasswordSource::Env
        );
        assert!(env_store.password_env_locked());
        assert!(env_store.verify_password("env-password"));
        assert!(!env_store.verify_password("file-password"));
        assert!(matches!(
            env_store.change_password("env-password", "newstrong3"),
            Err(CantoError::Conflict(_))
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
