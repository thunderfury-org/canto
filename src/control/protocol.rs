use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::config::{GatewayConfig, RefreshStatus, SourceLocatorKind, StartupLoadSource};

pub const CONTROL_SOCKET_FILE: &str = "canto.sock";

pub fn control_socket_path(work_dir: &Path) -> PathBuf {
    work_dir.join(CONTROL_SOCKET_FILE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleMode {
    Periodic,
    BackoffRetry,
    Disabled,
}

impl ScheduleMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Periodic => "periodic",
            Self::BackoffRetry => "backoff_retry",
            Self::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshTrigger {
    Periodic,
    Manual,
    Sighup,
    Netlink,
}

impl RefreshTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Periodic => "periodic",
            Self::Manual => "manual",
            Self::Sighup => "sighup",
            Self::Netlink => "netlink",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SingBoxOperation {
    Install,
    Bootstrap,
    Update,
    Rollback,
}

impl SingBoxOperation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Bootstrap => "bootstrap",
            Self::Update => "update",
            Self::Rollback => "rollback",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SingBoxUpdateStatus {
    Applied,
    UpToDate,
    RolledBack,
    Failed,
}

impl SingBoxUpdateStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::UpToDate => "up_to_date",
            Self::RolledBack => "rolled_back",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GatewayLifecycleState {
    Uninitialized,
    Stopped,
    Running,
    Error,
}

impl GatewayLifecycleState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Uninitialized => "uninitialized",
            Self::Stopped => "stopped",
            Self::Running => "running",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigChangeTier {
    Tier0Metadata,
    Tier1NetworkOnly,
    Tier2RestartRequired,
}

impl ConfigChangeTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tier0Metadata => "tier0",
            Self::Tier1NetworkOnly => "tier1",
            Self::Tier2RestartRequired => "tier2",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ControlRequest {
    Status,
    StartGateway,
    StopGateway,
    RestartSingBox,
    ApplyGatewayConfig {
        config: Box<GatewayConfig>,
    },
    InstallSingBox {
        #[serde(default)]
        version: Option<String>,
        #[serde(default)]
        force: bool,
    },
    RefreshSource {
        #[serde(default)]
        force: bool,
    },
    RefreshCnIp {
        #[serde(default)]
        force: bool,
    },
    RefreshNetwork {
        #[serde(default)]
        force: bool,
    },
    UpdateSingBox {
        #[serde(default)]
        version: Option<String>,
        #[serde(default)]
        force: bool,
    },
    RollbackSingBox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlResponse {
    Status {
        status: Box<GatewayStatusSnapshot>,
    },
    LifecycleResult {
        result: GatewayActionResponse,
    },
    RefreshResult {
        result: RefreshTriggerResponse,
    },
    CnIpRefreshResult {
        result: CnIpRefreshTriggerResponse,
    },
    NetworkRefreshResult {
        result: NetworkRefreshTriggerResponse,
    },
    SingBoxUpdateResult {
        result: SingBoxUpdateResponse,
    },
    Conflict {
        message: String,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayActionResponse {
    pub lifecycle: GatewayLifecycleState,
    pub message: String,
    pub sing_box_pid: Option<u32>,
    pub network_capture_active: bool,
    pub restarted_sing_box: bool,
    #[serde(default)]
    pub updated_nft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_tier: Option<ConfigChangeTier>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingBoxUpdateResponse {
    pub status: SingBoxUpdateStatus,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_version: Option<String>,
    pub restarted_sing_box: bool,
    pub sing_box_pid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshTriggerResponse {
    pub status: RefreshStatus,
    pub message: String,
    pub restarted_sing_box: bool,
    pub sing_box_pid: Option<u32>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CnIpRefreshTriggerResponse {
    pub status: RefreshStatus,
    pub message: String,
    pub updated_nft: bool,
    pub cidr_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6_cidr_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6_active_source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6_status: Option<RefreshStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkRefreshTriggerResponse {
    pub status: RefreshStatus,
    pub message: String,
    pub updated_nft: bool,
    pub policy_route_repaired: bool,
    pub lan_ipv4_cidrs: Vec<String>,
    pub lan_ipv6_cidrs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkObservabilitySnapshot {
    pub enabled: bool,
    pub watcher_active: bool,
    pub applied_lan_ipv4_cidrs: Vec<String>,
    pub applied_lan_ipv6_cidrs: Vec<String>,
    pub in_flight: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_attempt_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_trigger: Option<RefreshTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_applied_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<RefreshStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
    pub last_nft_updated: bool,
    pub last_policy_route_repaired: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryMode {
    #[default]
    Idle,
    StartupDelay,
    BackoffRetry,
}

impl RecoveryMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::StartupDelay => "startup_delay",
            Self::BackoffRetry => "backoff_retry",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryTrigger {
    StartupDelay,
    BootFailure,
    ChildExit,
    RuntimeFailure,
}

impl RecoveryTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StartupDelay => "startup_delay",
            Self::BootFailure => "boot_failure",
            Self::ChildExit => "child_exit",
            Self::RuntimeFailure => "runtime_failure",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecoveryObservabilitySnapshot {
    pub mode: RecoveryMode,
    pub startup_delay_secs: u64,
    pub in_flight: bool,
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_attempt_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_attempt_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_trigger: Option<RecoveryTrigger>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayStatusSnapshot {
    pub running: bool,
    pub lifecycle: GatewayLifecycleState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub network_capture_active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_api_ui_url: Option<String>,
    pub gateway_pid: u32,
    pub started_at: String,
    pub sing_box_pid: Option<u32>,
    #[serde(default)]
    pub recovery: RecoveryObservabilitySnapshot,
    #[serde(default)]
    pub network: NetworkObservabilitySnapshot,
    pub source: SourceObservabilitySnapshot,
    pub cn_ip: CnIpObservabilitySnapshot,
    pub sing_box: SingBoxObservabilitySnapshot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingBoxObservabilitySnapshot {
    pub binary_path: String,
    pub managed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    pub version_spec: String,
    pub asset_target: String,
    pub keep_backup: bool,
    pub has_backup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_version: Option<String>,
    pub in_flight: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_operation_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_operation: Option<SingBoxOperation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_target_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<SingBoxUpdateStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CnIpv6ObservabilitySnapshot {
    pub enabled: bool,
    pub cidr_count: usize,
    pub configured_sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<RefreshStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_applied_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CnIpObservabilitySnapshot {
    pub enabled: bool,
    pub cidr_count: usize,
    pub configured_sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_source_url: Option<String>,
    pub refresh_interval_secs: u64,
    pub in_flight: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_attempt_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_trigger: Option<RefreshTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_applied_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<RefreshStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
    pub consecutive_failures: u32,
    pub schedule_mode: ScheduleMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_refresh_at: Option<String>,
    #[serde(default)]
    pub ipv6: CnIpv6ObservabilitySnapshot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceObservabilitySnapshot {
    pub locator: String,
    pub kind: SourceLocatorKind,
    pub startup_source: StartupLoadSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_fallback_error: Option<String>,
    pub refresh_interval_secs: u64,
    pub in_flight: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_attempt_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_trigger: Option<RefreshTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_applied_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<RefreshStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
    pub consecutive_failures: u32,
    pub schedule_mode: ScheduleMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_refresh_at: Option<String>,
}
