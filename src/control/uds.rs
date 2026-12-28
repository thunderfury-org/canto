use std::path::{Path, PathBuf};

use crate::control::protocol::{
    CnIpRefreshTriggerResponse, GatewayStatusSnapshot, RefreshTriggerResponse,
    SingBoxUpdateResponse,
};
#[cfg(unix)]
use crate::control::protocol::{ControlRequest, ControlResponse};
use crate::control::state::GatewayControlHandle;
use crate::error::{CantoError, Result};

#[cfg(unix)]
const MAX_LINE_BYTES: u64 = 64 * 1024;
#[cfg(unix)]
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
#[cfg(unix)]
const STATUS_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// Covers worst-case `--force` refresh waiting behind an in-flight non-force refresh:
/// 30s (first HTTP fetch) + 30s (forced HTTP fetch) + 5s (graceful sing-box stop) + slack.
#[cfg(unix)]
const REFRESH_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);
/// Covers worst-case `--force` CN IP refresh waiting behind a 3-mirror non-force refresh
/// (3 * 15s + 3 * 15s + nft apply + slack).
#[cfg(unix)]
const CN_IP_REFRESH_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
/// Covers worst-case online **sing-box binary** update (API + 240s download + extract + check +
/// graceful stop + 10s health window + rollback slack).
#[cfg(unix)]
const SINGBOX_UPDATE_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

#[cfg(unix)]
struct SocketFileGuard {
    path: PathBuf,
}

#[cfg(unix)]
impl Drop for SocketFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Non-destructively probes whether a live canto gateway instance is listening on `socket_path`.
/// Never removes stale socket files (unlike `ensure_no_active_instance`).
pub async fn is_control_socket_active(socket_path: &Path) -> Result<bool> {
    #[cfg(unix)]
    {
        use std::io::ErrorKind;
        use std::os::unix::fs::FileTypeExt;
        use tokio::net::UnixStream;

        let meta = match std::fs::symlink_metadata(socket_path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => {
                return Err(CantoError::Process(format!(
                    "Failed to inspect control socket '{}': {e}",
                    socket_path.display()
                )));
            }
        };
        if !meta.file_type().is_socket() {
            return Ok(false);
        }
        match tokio::time::timeout(
            std::time::Duration::from_secs(1),
            UnixStream::connect(socket_path),
        )
        .await
        {
            Ok(Ok(_stream)) => Ok(true),
            Err(_) => Ok(true),
            Ok(Err(e))
                if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) =>
            {
                Ok(false)
            }
            Ok(Err(e)) => Err(CantoError::Process(format!(
                "Failed to probe control socket '{}': {e}",
                socket_path.display()
            ))),
        }
    }

    #[cfg(not(unix))]
    {
        let _ = socket_path;
        Ok(false)
    }
}

/// Verifies that no live canto gateway instance already owns `socket_path`.
/// Cleans up stale sockets left behind by crashed processes.
pub async fn ensure_no_active_instance(socket_path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::ErrorKind;
        use std::os::unix::fs::FileTypeExt;
        use tokio::net::UnixStream;

        let meta = match std::fs::symlink_metadata(socket_path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                return Err(CantoError::Process(format!(
                    "Failed to inspect control socket '{}': {e}",
                    socket_path.display()
                )));
            }
        };

        if !meta.file_type().is_socket() {
            return Err(CantoError::Process(format!(
                "Control socket path '{}' exists and is not a Unix socket",
                socket_path.display()
            )));
        }

        match tokio::time::timeout(
            std::time::Duration::from_secs(1),
            UnixStream::connect(socket_path),
        )
        .await
        {
            Ok(Ok(_stream)) => Err(CantoError::Conflict(format!(
                "Another canto gateway instance is already running (control socket '{}' is active)",
                socket_path.display()
            ))),
            Err(_) => Err(CantoError::Conflict(format!(
                "Another canto gateway instance appears active (connect to '{}' timed out)",
                socket_path.display()
            ))),
            Ok(Err(e))
                if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) =>
            {
                tracing::warn!("Removing stale control socket '{}'", socket_path.display());
                if let Err(remove_err) = std::fs::remove_file(socket_path)
                    && remove_err.kind() != ErrorKind::NotFound
                {
                    return Err(CantoError::Process(format!(
                        "Failed to remove stale control socket '{}': {remove_err}",
                        socket_path.display()
                    )));
                }
                Ok(())
            }
            Ok(Err(e)) => Err(CantoError::Process(format!(
                "Failed to probe existing control socket '{}': {e}",
                socket_path.display()
            ))),
        }
    }

    #[cfg(not(unix))]
    {
        let _ = socket_path;
        Ok(())
    }
}

/// Exclusive bound Unix socket held from the very beginning of `canto run`
/// to prevent TOCTOU races with concurrent startup and clean up on early exit.
pub struct BoundControlSocket {
    #[cfg(unix)]
    listener: tokio::net::UnixListener,
    #[cfg(unix)]
    _socket_guard: SocketFileGuard,
}

impl BoundControlSocket {
    pub async fn bind(socket_path: PathBuf) -> Result<Self> {
        #[cfg(unix)]
        {
            use std::io::ErrorKind;
            use std::os::unix::fs::PermissionsExt;

            ensure_no_active_instance(&socket_path).await?;
            if let Some(parent) = socket_path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            let listener = tokio::net::UnixListener::bind(&socket_path).map_err(|e| {
                if matches!(e.kind(), ErrorKind::AlreadyExists | ErrorKind::AddrInUse) {
                    CantoError::Conflict(format!(
                        "Another canto gateway instance already bound control socket '{}'",
                        socket_path.display()
                    ))
                } else {
                    CantoError::Process(format!(
                        "Failed to bind control socket '{}': {e}",
                        socket_path.display()
                    ))
                }
            })?;
            let guard = SocketFileGuard {
                path: socket_path.clone(),
            };
            let perms = std::fs::Permissions::from_mode(0o600);
            std::fs::set_permissions(&socket_path, perms).map_err(|e| {
                CantoError::Process(format!(
                    "Failed to set permissions on control socket '{}': {e}",
                    socket_path.display()
                ))
            })?;
            tracing::info!(
                "Gateway control socket listening on {}",
                socket_path.display()
            );
            Ok(Self {
                listener,
                _socket_guard: guard,
            })
        }

        #[cfg(not(unix))]
        {
            let _ = socket_path;
            Ok(Self {})
        }
    }

    pub fn into_server(self, handle: GatewayControlHandle) -> ControlServer {
        #[cfg(unix)]
        {
            ControlServer {
                listener: self.listener,
                handle,
                _socket_guard: self._socket_guard,
            }
        }

        #[cfg(not(unix))]
        {
            let _ = handle;
            ControlServer {}
        }
    }
}

pub struct ControlServer {
    #[cfg(unix)]
    listener: tokio::net::UnixListener,
    #[cfg(unix)]
    handle: GatewayControlHandle,
    #[cfg(unix)]
    _socket_guard: SocketFileGuard,
}

impl ControlServer {
    pub async fn bind(socket_path: PathBuf, handle: GatewayControlHandle) -> Result<Self> {
        Ok(BoundControlSocket::bind(socket_path)
            .await?
            .into_server(handle))
    }

    pub async fn run_with_signal<F>(self, shutdown_signal: F) -> Result<()>
    where
        F: std::future::Future<Output = ()> + Send,
    {
        #[cfg(unix)]
        {
            tokio::pin!(shutdown_signal);
            loop {
                tokio::select! {
                    _ = &mut shutdown_signal => {
                        tracing::info!("Gateway control socket stopped");
                        return Ok(());
                    }
                    accept_res = self.listener.accept() => {
                        match accept_res {
                            Ok((stream, _addr)) => {
                                let handle = self.handle.clone();
                                tokio::spawn(async move {
                                    if let Err(e) = handle_connection(stream, handle).await {
                                        tracing::debug!("Control socket client error: {e}");
                                    }
                                });
                            }
                            Err(e) => {
                                tracing::warn!("Control socket accept error: {e}");
                            }
                        }
                    }
                }
            }
        }

        #[cfg(not(unix))]
        {
            shutdown_signal.await;
            Ok(())
        }
    }
}

#[cfg(unix)]
async fn handle_connection(
    stream: tokio::net::UnixStream,
    handle: GatewayControlHandle,
) -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);

    loop {
        let mut line = String::new();
        let read = (&mut reader)
            .take(MAX_LINE_BYTES + 1)
            .read_line(&mut line)
            .await?;
        if read == 0 {
            return Ok(());
        }
        if line.len() as u64 > MAX_LINE_BYTES {
            let err = ControlResponse::Error {
                message: "control request exceeds 64 KiB limit".to_string(),
            };
            write_json_line(&mut writer, &err).await?;
            return Ok(());
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<ControlRequest>(trimmed) {
            Ok(ControlRequest::Status) => ControlResponse::Status {
                status: Box::new(handle.snapshot()),
            },
            Ok(ControlRequest::RefreshSource { force }) => {
                match handle.refresh_source(force).await {
                    Ok(result) => ControlResponse::RefreshResult { result },
                    Err(e) => ControlResponse::Error {
                        message: e.to_string(),
                    },
                }
            }
            Ok(ControlRequest::RefreshCnIp { force }) => match handle.refresh_cn_ip(force).await {
                Ok(result) => ControlResponse::CnIpRefreshResult { result },
                Err(e) => ControlResponse::Error {
                    message: e.to_string(),
                },
            },
            Ok(ControlRequest::UpdateSingBox { version, force }) => {
                match handle.update_sing_box(version, force).await {
                    Ok(result) => ControlResponse::SingBoxUpdateResult { result },
                    Err(CantoError::Conflict(message)) => ControlResponse::Conflict { message },
                    Err(e) => ControlResponse::Error {
                        message: e.to_string(),
                    },
                }
            }
            Ok(ControlRequest::RollbackSingBox) => match handle.rollback_sing_box().await {
                Ok(result) => ControlResponse::SingBoxUpdateResult { result },
                Err(CantoError::Conflict(message)) => ControlResponse::Conflict { message },
                Err(e) => ControlResponse::Error {
                    message: e.to_string(),
                },
            },
            Err(e) => ControlResponse::Error {
                message: format!("invalid control request: {e}"),
            },
        };

        write_json_line(&mut writer, &response).await?;
    }
}

#[cfg(unix)]
async fn write_json_line(
    writer: &mut tokio::net::unix::OwnedWriteHalf,
    response: &ControlResponse,
) -> Result<()> {
    use tokio::io::AsyncWriteExt;

    let mut payload = serde_json::to_vec(response)?;
    payload.push(b'\n');
    writer.write_all(&payload).await?;
    writer.flush().await?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ControlClient {
    socket_path: PathBuf,
}

impl ControlClient {
    pub fn new(socket_path: PathBuf) -> Self {
        Self { socket_path }
    }

    pub async fn status(&self) -> Result<GatewayStatusSnapshot> {
        match self.status_if_running().await? {
            Some(status) => Ok(status),
            None => Err(CantoError::Process(format!(
                "canto gateway is not running (control socket '{}' unavailable); start with `canto run`",
                self.socket_path.display()
            ))),
        }
    }

    pub async fn status_if_running(&self) -> Result<Option<GatewayStatusSnapshot>> {
        #[cfg(unix)]
        {
            match self
                .send_request(&ControlRequest::Status, STATUS_READ_TIMEOUT)
                .await
            {
                Ok(Some(ControlResponse::Status { status })) => Ok(Some(*status)),
                Ok(Some(ControlResponse::Error { message })) => Err(CantoError::Process(message)),
                Ok(Some(_)) => Err(CantoError::Process(
                    "Unexpected control socket response for status request".to_string(),
                )),
                Ok(None) => Ok(None),
                Err(e) => Err(e),
            }
        }

        #[cfg(not(unix))]
        {
            Ok(None)
        }
    }

    pub async fn refresh_source(&self, force: bool) -> Result<RefreshTriggerResponse> {
        #[cfg(unix)]
        {
            match self
                .send_request(
                    &ControlRequest::RefreshSource { force },
                    REFRESH_READ_TIMEOUT,
                )
                .await?
            {
                Some(ControlResponse::RefreshResult { result }) => Ok(result),
                Some(ControlResponse::Error { message }) => Err(CantoError::Process(message)),
                Some(_) => Err(CantoError::Process(
                    "Unexpected control socket response for refresh request".to_string(),
                )),
                None => Err(CantoError::Process(format!(
                    "canto gateway is not running (control socket '{}' unavailable); start `canto run` or use `canto config generate` for offline generation",
                    self.socket_path.display()
                ))),
            }
        }

        #[cfg(not(unix))]
        {
            let _ = force;
            Err(CantoError::Process(
                "Control socket refresh is only supported on Unix platforms".to_string(),
            ))
        }
    }

    pub async fn refresh_cn_ip(&self, force: bool) -> Result<CnIpRefreshTriggerResponse> {
        #[cfg(unix)]
        {
            match self
                .send_request(
                    &ControlRequest::RefreshCnIp { force },
                    CN_IP_REFRESH_READ_TIMEOUT,
                )
                .await?
            {
                Some(ControlResponse::CnIpRefreshResult { result }) => Ok(result),
                Some(ControlResponse::Error { message }) => Err(CantoError::Process(message)),
                Some(_) => Err(CantoError::Process(
                    "Unexpected control socket response for CN IP refresh request".to_string(),
                )),
                None => Err(CantoError::Process(format!(
                    "canto gateway is not running (control socket '{}' unavailable); start `canto run` or use `canto config update-cn-ip` for offline update",
                    self.socket_path.display()
                ))),
            }
        }

        #[cfg(not(unix))]
        {
            let _ = force;
            Err(CantoError::Process(
                "Control socket refresh is only supported on Unix platforms".to_string(),
            ))
        }
    }

    pub async fn update_sing_box(
        &self,
        version: Option<String>,
        force: bool,
    ) -> Result<SingBoxUpdateResponse> {
        #[cfg(unix)]
        {
            match self
                .send_request(
                    &ControlRequest::UpdateSingBox { version, force },
                    SINGBOX_UPDATE_READ_TIMEOUT,
                )
                .await?
            {
                Some(ControlResponse::SingBoxUpdateResult { result }) => Ok(result),
                Some(ControlResponse::Conflict { message }) => Err(CantoError::Conflict(message)),
                Some(ControlResponse::Error { message }) => Err(CantoError::Process(message)),
                Some(_) => Err(CantoError::Process(
                    "Unexpected control socket response for sing-box update request".to_string(),
                )),
                None => Err(CantoError::Process(format!(
                    "canto gateway is not running (control socket '{}' unavailable); start `canto run` or use `canto singbox install` for offline installation",
                    self.socket_path.display()
                ))),
            }
        }

        #[cfg(not(unix))]
        {
            let _ = (version, force);
            Err(CantoError::Process(
                "Control socket sing-box update is only supported on Unix platforms".to_string(),
            ))
        }
    }

    pub async fn rollback_sing_box(&self) -> Result<SingBoxUpdateResponse> {
        #[cfg(unix)]
        {
            match self
                .send_request(
                    &ControlRequest::RollbackSingBox,
                    SINGBOX_UPDATE_READ_TIMEOUT,
                )
                .await?
            {
                Some(ControlResponse::SingBoxUpdateResult { result }) => Ok(result),
                Some(ControlResponse::Conflict { message }) => Err(CantoError::Conflict(message)),
                Some(ControlResponse::Error { message }) => Err(CantoError::Process(message)),
                Some(_) => Err(CantoError::Process(
                    "Unexpected control socket response for sing-box rollback request".to_string(),
                )),
                None => Err(CantoError::Process(format!(
                    "canto gateway is not running (control socket '{}' unavailable); start `canto run` or use `canto singbox rollback --offline`",
                    self.socket_path.display()
                ))),
            }
        }

        #[cfg(not(unix))]
        {
            Err(CantoError::Process(
                "Control socket sing-box rollback is only supported on Unix platforms".to_string(),
            ))
        }
    }

    #[cfg(unix)]
    async fn send_request(
        &self,
        request: &ControlRequest,
        read_timeout: std::time::Duration,
    ) -> Result<Option<ControlResponse>> {
        use std::io::ErrorKind;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::UnixStream;

        let stream =
            match tokio::time::timeout(CONNECT_TIMEOUT, UnixStream::connect(&self.socket_path))
                .await
            {
                Ok(Ok(stream)) => stream,
                Ok(Err(e))
                    if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) =>
                {
                    return Ok(None);
                }
                Ok(Err(e)) => {
                    return Err(CantoError::Process(format!(
                        "Failed to connect to control socket '{}': {e}",
                        self.socket_path.display()
                    )));
                }
                Err(_) => {
                    return Err(CantoError::Process(format!(
                        "Timed out connecting to control socket '{}'",
                        self.socket_path.display()
                    )));
                }
            };

        let (reader, mut writer) = stream.into_split();
        let mut payload = serde_json::to_vec(request)?;
        payload.push(b'\n');
        writer.write_all(&payload).await?;
        writer.flush().await?;

        let mut line = String::new();
        let mut reader = BufReader::new(reader);
        let read = tokio::time::timeout(read_timeout, reader.read_line(&mut line))
            .await
            .map_err(|_| {
                CantoError::Process(format!(
                    "Timed out waiting for response from control socket '{}'",
                    self.socket_path.display()
                ))
            })??;
        if read == 0 {
            return Err(CantoError::Process(format!(
                "Control socket '{}' closed before sending a response",
                self.socket_path.display()
            )));
        }

        let response: ControlResponse = serde_json::from_str(line.trim()).map_err(|e| {
            CantoError::Process(format!("Invalid response from control socket: {e}"))
        })?;
        Ok(Some(response))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;
    #[cfg(unix)]
    use crate::config::{RefreshStatus, SourceLocator, SourceLocatorKind, StartupLoadSource};
    #[cfg(unix)]
    use crate::control::state::{GatewayCommand, InitialCnIpStatusConfig, InitialStatusConfig};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    #[cfg(unix)]
    use tokio::sync::oneshot;

    #[cfg(unix)]
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "canto_uds_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn make_handle(
        cn_ip: InitialCnIpStatusConfig,
    ) -> (
        GatewayControlHandle,
        tokio::sync::mpsc::Receiver<GatewayCommand>,
    ) {
        GatewayControlHandle::new(InitialStatusConfig {
            locator: SourceLocator::parse("https://example.com/sub").unwrap(),
            startup_source: StartupLoadSource::Live,
            startup_fallback_error: None,
            source_interval: Some(std::time::Duration::from_secs(3600)),
            cn_ip,
            sing_box: crate::control::InitialSingBoxStatusConfig::default(),
        })
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_uds_permissions_conflict_stale_cleanup_and_drop() {
        let dir = temp_dir("lifecycle");
        let sock = dir.join("canto.sock");
        let (handle, mut cmd_rx) = make_handle(InitialCnIpStatusConfig {
            enabled: true,
            disabled_reason: None,
            configured_sources: vec!["https://mirror.example/cn.txt".to_string()],
            active_source_url: None,
            cidr_count: 5,
            updated_at_unix: Some(1_767_225_600),
            downloaded_on_startup: true,
            startup_note: None,
            interval: Some(std::time::Duration::from_secs(604_800)),
        });

        let server = ControlServer::bind(sock.clone(), handle.clone())
            .await
            .unwrap();
        let mode = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let (tx, rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            server
                .run_with_signal(async {
                    let _ = rx.await;
                })
                .await
        });

        let conflict = ensure_no_active_instance(&sock).await.unwrap_err();
        assert!(matches!(conflict, CantoError::Conflict(_)), "{conflict}");

        let client = ControlClient::new(sock.clone());
        let status = client.status().await.unwrap();
        assert!(status.running);
        assert_eq!(status.source.kind, SourceLocatorKind::Url);
        assert!(status.cn_ip.enabled);
        assert_eq!(status.cn_ip.cidr_count, 5);

        let refresh_task = {
            let client = client.clone();
            tokio::spawn(async move { client.refresh_source(false).await })
        };
        let GatewayCommand::RefreshSource { guard, .. } = cmd_rx.recv().await.unwrap() else {
            panic!("expected RefreshSource");
        };
        assert!(client.status().await.unwrap().source.in_flight);
        guard.complete(Ok(RefreshTriggerResponse {
            status: RefreshStatus::Unchanged,
            message: "unchanged".to_string(),
            restarted_sing_box: false,
            sing_box_pid: None,
            source: "https://example.com/sub".to_string(),
        }));
        let res = refresh_task.await.unwrap().unwrap();
        assert_eq!(res.status, RefreshStatus::Unchanged);

        let cn_task = {
            let client = client.clone();
            tokio::spawn(async move { client.refresh_cn_ip(true).await })
        };
        let GatewayCommand::RefreshCnIp {
            force: cn_force,
            guard: cn_guard,
        } = cmd_rx.recv().await.unwrap()
        else {
            panic!("expected RefreshCnIp");
        };
        assert!(cn_force);
        assert!(client.status().await.unwrap().cn_ip.in_flight);
        cn_guard.complete(Ok(CnIpRefreshTriggerResponse {
            status: RefreshStatus::Applied,
            message: "applied".to_string(),
            updated_nft: true,
            cidr_count: 8,
            active_source_url: Some("https://mirror.example/cn.txt".to_string()),
        }));
        let cn_res = cn_task.await.unwrap().unwrap();
        assert_eq!(cn_res.status, RefreshStatus::Applied);
        assert_eq!(cn_res.cidr_count, 8);

        let _ = tx.send(());
        task.await.unwrap().unwrap();
        assert!(!sock.exists());

        assert!(client.status_if_running().await.unwrap().is_none());
        let offline_err = client.refresh_cn_ip(false).await.unwrap_err().to_string();
        assert!(offline_err.contains("update-cn-ip"), "{offline_err}");

        let _stale = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        drop(_stale);
        assert!(sock.exists());
        ensure_no_active_instance(&sock).await.unwrap();
        assert!(!sock.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_uds_refresh_cn_ip_disabled_returns_error() {
        let dir = temp_dir("cn_ip_disabled");
        let sock = dir.join("canto.sock");
        let (handle, _cmd_rx) = make_handle(InitialCnIpStatusConfig::disabled(
            Vec::new(),
            "network.bypass_cn is false",
        ));
        let server = ControlServer::bind(sock.clone(), handle).await.unwrap();
        let (tx, rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            server
                .run_with_signal(async {
                    let _ = rx.await;
                })
                .await
        });
        let client = ControlClient::new(sock);
        let st = client.status().await.unwrap();
        assert!(!st.cn_ip.enabled);
        let err = client.refresh_cn_ip(false).await.unwrap_err().to_string();
        assert!(err.contains("bypass_cn"), "{err}");
        let _ = tx.send(());
        task.await.unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_uds_sing_box_conflict_and_offline_hint() {
        let dir = temp_dir("sb_conflict");
        let sock = dir.join("canto.sock");
        let (handle, mut cmd_rx) = make_handle(InitialCnIpStatusConfig::disabled(
            Vec::new(),
            "network.bypass_cn is false",
        ));
        let server = ControlServer::bind(sock.clone(), handle).await.unwrap();
        let (tx, rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            server
                .run_with_signal(async {
                    let _ = rx.await;
                })
                .await
        });

        let client = ControlClient::new(sock.clone());
        assert!(is_control_socket_active(&sock).await.unwrap());
        let st = client.status().await.unwrap();
        assert!(!st.sing_box.in_flight);

        let c1 = client.clone();
        let t1 = tokio::spawn(async move { c1.update_sing_box(None, false).await });
        let GatewayCommand::UpdateSingBox { guard, .. } = cmd_rx.recv().await.unwrap() else {
            panic!("expected UpdateSingBox");
        };
        assert!(client.status().await.unwrap().sing_box.in_flight);
        assert!(matches!(
            client.update_sing_box(None, true).await,
            Err(CantoError::Conflict(_))
        ));
        assert!(matches!(
            client.rollback_sing_box().await,
            Err(CantoError::Conflict(_))
        ));

        guard.complete(Ok(SingBoxUpdateResponse {
            status: crate::control::SingBoxUpdateStatus::UpToDate,
            message: "up to date".to_string(),
            previous_version: Some("1.14.9".to_string()),
            current_version: Some("1.14.9".to_string()),
            target_version: Some("1.14.9".to_string()),
            restarted_sing_box: false,
            sing_box_pid: None,
        }));
        assert_eq!(
            t1.await.unwrap().unwrap().status,
            crate::control::SingBoxUpdateStatus::UpToDate
        );

        let _ = tx.send(());
        task.await.unwrap().unwrap();
        assert!(!is_control_socket_active(&sock).await.unwrap());
        let off_up = client
            .update_sing_box(None, false)
            .await
            .unwrap_err()
            .to_string();
        assert!(off_up.contains("install"), "{off_up}");
        let off_rb = client.rollback_sing_box().await.unwrap_err().to_string();
        assert!(off_rb.contains("--offline"), "{off_rb}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_bound_control_socket_prevents_race_and_cleans_up_on_drop() {
        let dir = temp_dir("bound_guard");
        let sock = dir.join("canto.sock");

        let bound = BoundControlSocket::bind(sock.clone()).await.unwrap();
        assert!(sock.exists());
        let conflict = BoundControlSocket::bind(sock.clone()).await;
        assert!(matches!(conflict, Err(CantoError::Conflict(_))));
        drop(bound);
        assert!(!sock.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
