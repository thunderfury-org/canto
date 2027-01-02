pub mod cnip;
pub mod lifecycle;
pub mod logs;
pub mod network;
pub mod protocol;
pub mod recovery;
pub mod schedule;
pub mod singbox;
pub mod state;
pub mod uds;

pub use cnip::{
    CnIpv6RefreshOutcomeRecord, DualCnIpRefreshRequest, InitialCnIpv6StatusConfig,
    combine_dual_status, execute_cn_ip_dual_refresh, execute_cn_ip_sighup_dual_reload,
};
pub use lifecycle::{InitialLifecycleConfig, LifecycleOpGuard, classify_config_change};
pub use logs::{DEFAULT_LOG_CAPACITY, LogEntry, LogFilter, LogRingBuffer, LogSource};
pub use network::NetworkRefreshOutcomeRecord;
pub use protocol::{
    CONTROL_SOCKET_FILE, CnIpObservabilitySnapshot, CnIpRefreshTriggerResponse,
    CnIpv6ObservabilitySnapshot, ConfigChangeTier, ControlRequest, ControlResponse,
    GatewayActionResponse, GatewayLifecycleState, GatewayStatusSnapshot,
    NetworkObservabilitySnapshot, NetworkRefreshTriggerResponse, RecoveryMode,
    RecoveryObservabilitySnapshot, RecoveryTrigger, RefreshTrigger, RefreshTriggerResponse,
    ScheduleMode, SingBoxObservabilitySnapshot, SingBoxOperation, SingBoxUpdateResponse,
    SingBoxUpdateStatus, SourceObservabilitySnapshot, control_socket_path,
};
pub use recovery::{
    AutoRecoveryGuard, DEFAULT_RECOVERY_BACKOFF_STEPS, DEFAULT_RECOVERY_STABILITY_WINDOW,
    RecoveryPolicy, RecoverySchedule,
};
pub use schedule::{
    BACKOFF_STEPS_SECS, OVERDUE_STARTUP_BUFFER, RefreshSchedule, SourceRefreshSchedule,
};
pub use singbox::{
    CommittedMetaInput, InitialSingBoxStatusConfig, PendingSingBoxSwitch, SingBoxInflightGuard,
    SingBoxOutcomeUpdate, build_committed_meta, spawn_sing_box_update_staging,
};
pub use state::{
    CnIpInflightGuard, CnIpRefreshOutcomeRecord, GatewayCommand, GatewayControlHandle,
    InflightGuard, InitialCnIpStatusConfig, InitialStatusConfig, NetworkInflightGuard,
    PendingRefreshReply, SourceInflightGuard, StandbyInstallOverrides, execute_cn_ip_refresh,
    execute_cn_ip_sighup_reload, execute_source_refresh,
};
pub use uds::{
    BoundControlSocket, ControlClient, ControlServer, ensure_no_active_instance,
    is_control_socket_active,
};
