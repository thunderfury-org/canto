use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::config::{RefreshStatus, SourceLocatorKind, StartupLoadSource};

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
}

impl RefreshTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Periodic => "periodic",
            Self::Manual => "manual",
            Self::Sighup => "sighup",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ControlRequest {
    Status,
    RefreshSource {
        #[serde(default)]
        force: bool,
    },
    RefreshCnIp {
        #[serde(default)]
        force: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlResponse {
    Status { status: Box<GatewayStatusSnapshot> },
    RefreshResult { result: RefreshTriggerResponse },
    CnIpRefreshResult { result: CnIpRefreshTriggerResponse },
    Error { message: String },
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayStatusSnapshot {
    pub running: bool,
    pub gateway_pid: u32,
    pub started_at: String,
    pub sing_box_pid: Option<u32>,
    pub source: SourceObservabilitySnapshot,
    pub cn_ip: CnIpObservabilitySnapshot,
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
