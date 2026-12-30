use std::path::{Path, PathBuf};

use crate::config::GatewayConfig;
use crate::control::protocol::{
    CnIpRefreshTriggerResponse, GatewayActionResponse, GatewayStatusSnapshot,
    NetworkRefreshTriggerResponse, RefreshTriggerResponse, SingBoxUpdateResponse,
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
/// Covers worst-case `--force` network topology refresh waiting behind an in-flight pass.
#[cfg(unix)]
const NETWORK_REFRESH_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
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

#[cfg(unix)]
enum SocketProbe {
    Absent,
    NotSocket,
    Active,
    Stale,
}

#[cfg(unix)]
async fn probe_control_socket(socket_path: &Path) -> Result<SocketProbe> {
    use std::io::ErrorKind;
    use std::os::unix::fs::FileTypeExt;
    use tokio::net::UnixStream;

    let meta = match std::fs::symlink_metadata(socket_path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(SocketProbe::Absent),
        Err(e) => {
            return Err(CantoError::Process(format!(
                "Failed to inspect control socket '{}': {e}",
                socket_path.display()
            )));
        }
    };
    if !meta.file_type().is_socket() {
        return Ok(SocketProbe::NotSocket);
    }
    match tokio::time::timeout(
        std::time::Duration::from_secs(1),
        UnixStream::connect(socket_path),
    )
    .await
    {
        Ok(Ok(_)) | Err(_) => Ok(SocketProbe::Active),
        Ok(Err(e)) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) => {
            Ok(SocketProbe::Stale)
        }
        Ok(Err(e)) => Err(CantoError::Process(format!(
            "Failed to probe control socket '{}': {e}",
            socket_path.display()
        ))),
    }
}

/// Non-destructively probes whether a live canto gateway instance is listening on `socket_path`.
/// Never removes stale socket files (unlike `ensure_no_active_instance`).
pub async fn is_control_socket_active(socket_path: &Path) -> Result<bool> {
    #[cfg(unix)]
    {
        Ok(matches!(
            probe_control_socket(socket_path).await?,
            SocketProbe::Active
        ))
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

        match probe_control_socket(socket_path).await? {
            SocketProbe::Absent => Ok(()),
            SocketProbe::NotSocket => Err(CantoError::Process(format!(
                "Control socket path '{}' exists and is not a Unix socket",
                socket_path.display()
            ))),
            SocketProbe::Active => Err(CantoError::Conflict(format!(
                "Another canto gateway instance is already running (control socket '{}' is active)",
                socket_path.display()
            ))),
            SocketProbe::Stale => {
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
            Ok(ControlRequest::StartGateway) => map_lifecycle_result(handle.start_gateway().await),
            Ok(ControlRequest::StopGateway) => map_lifecycle_result(handle.stop_gateway().await),
            Ok(ControlRequest::RestartSingBox) => {
                map_lifecycle_result(handle.restart_sing_box().await)
            }
            Ok(ControlRequest::ApplyGatewayConfig { config }) => {
                map_lifecycle_result(handle.apply_gateway_config(*config).await)
            }
            Ok(ControlRequest::InstallSingBox { version, force }) => map_lifecycle_result(
                handle
                    .install_sing_box_standby(
                        version,
                        force,
                        crate::control::StandbyInstallOverrides::default(),
                    )
                    .await,
            ),
            Ok(ControlRequest::RefreshSource { force }) => {
                match handle.refresh_source(force).await {
                    Ok(result) => ControlResponse::RefreshResult { result },
                    Err(CantoError::Conflict(message)) => ControlResponse::Conflict { message },
                    Err(e) => ControlResponse::Error {
                        message: e.to_string(),
                    },
                }
            }
            Ok(ControlRequest::RefreshCnIp { force }) => match handle.refresh_cn_ip(force).await {
                Ok(result) => ControlResponse::CnIpRefreshResult { result },
                Err(CantoError::Conflict(message)) => ControlResponse::Conflict { message },
                Err(e) => ControlResponse::Error {
                    message: e.to_string(),
                },
            },
            Ok(ControlRequest::RefreshNetwork { force }) => {
                match handle.refresh_network(force).await {
                    Ok(result) => ControlResponse::NetworkRefreshResult { result },
                    Err(CantoError::Conflict(message)) => ControlResponse::Conflict { message },
                    Err(e) => ControlResponse::Error {
                        message: e.to_string(),
                    },
                }
            }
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
fn map_lifecycle_result(res: Result<GatewayActionResponse>) -> ControlResponse {
    match res {
        Ok(result) => ControlResponse::LifecycleResult { result },
        Err(CantoError::Conflict(message)) => ControlResponse::Conflict { message },
        Err(e) => ControlResponse::Error {
            message: e.to_string(),
        },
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
                Some(ControlResponse::Conflict { message }) => Err(CantoError::Conflict(message)),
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
                Some(ControlResponse::Conflict { message }) => Err(CantoError::Conflict(message)),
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

    pub async fn refresh_network(&self, force: bool) -> Result<NetworkRefreshTriggerResponse> {
        #[cfg(unix)]
        {
            match self
                .send_request(
                    &ControlRequest::RefreshNetwork { force },
                    NETWORK_REFRESH_READ_TIMEOUT,
                )
                .await?
            {
                Some(ControlResponse::NetworkRefreshResult { result }) => Ok(result),
                Some(ControlResponse::Conflict { message }) => Err(CantoError::Conflict(message)),
                Some(ControlResponse::Error { message }) => Err(CantoError::Process(message)),
                Some(_) => Err(CantoError::Process(
                    "Unexpected control socket response for network refresh request".to_string(),
                )),
                None => Err(CantoError::Process(format!(
                    "canto gateway is not running (control socket '{}' unavailable); start `canto run` before refreshing network rules",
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

    pub async fn start_gateway(&self) -> Result<GatewayActionResponse> {
        self.send_lifecycle(&ControlRequest::StartGateway, SINGBOX_UPDATE_READ_TIMEOUT)
            .await
    }

    pub async fn stop_gateway(&self) -> Result<GatewayActionResponse> {
        self.send_lifecycle(&ControlRequest::StopGateway, STATUS_READ_TIMEOUT)
            .await
    }

    pub async fn restart_sing_box(&self) -> Result<GatewayActionResponse> {
        self.send_lifecycle(&ControlRequest::RestartSingBox, REFRESH_READ_TIMEOUT)
            .await
    }

    pub async fn apply_gateway_config(
        &self,
        config: GatewayConfig,
    ) -> Result<GatewayActionResponse> {
        self.send_lifecycle(
            &ControlRequest::ApplyGatewayConfig {
                config: Box::new(config),
            },
            SINGBOX_UPDATE_READ_TIMEOUT,
        )
        .await
    }

    pub async fn install_sing_box(
        &self,
        version: Option<String>,
        force: bool,
    ) -> Result<GatewayActionResponse> {
        self.send_lifecycle(
            &ControlRequest::InstallSingBox { version, force },
            SINGBOX_UPDATE_READ_TIMEOUT,
        )
        .await
    }

    async fn send_lifecycle(
        &self,
        request: &ControlRequest,
        timeout: std::time::Duration,
    ) -> Result<GatewayActionResponse> {
        #[cfg(unix)]
        {
            match self.send_request(request, timeout).await? {
                Some(ControlResponse::LifecycleResult { result }) => Ok(result),
                Some(ControlResponse::Conflict { message }) => Err(CantoError::Conflict(message)),
                Some(ControlResponse::Error { message }) => Err(CantoError::Process(message)),
                Some(_) => Err(CantoError::Process(
                    "Unexpected control socket response for lifecycle request".to_string(),
                )),
                None => Err(CantoError::Process(format!(
                    "canto gateway is not running (control socket '{}' unavailable)",
                    self.socket_path.display()
                ))),
            }
        }

        #[cfg(not(unix))]
        {
            let _ = (request, timeout);
            Err(CantoError::Process(
                "Control socket lifecycle commands are only supported on Unix platforms"
                    .to_string(),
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
#[path = "uds_tests.rs"]
mod tests;
