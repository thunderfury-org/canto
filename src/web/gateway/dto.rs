use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::config::{
    GatewayConfig, Ipv6Policy, MarkMatch, NetworkSettings, PortsFilter, RefreshStatus,
    SingBoxSettings, SingBoxUpdateSettings, SourceLocatorKind, StartupLoadSource,
};
use crate::control::{
    CnIpObservabilitySnapshot, CnIpRefreshTriggerResponse, CnIpv6ObservabilitySnapshot,
    ConfigChangeTier, GatewayActionResponse, GatewayLifecycleState, GatewayStatusSnapshot,
    NetworkObservabilitySnapshot, NetworkRefreshTriggerResponse, RecoveryMode,
    RecoveryObservabilitySnapshot, RecoveryTrigger, RefreshTrigger, RefreshTriggerResponse,
    ScheduleMode, SingBoxObservabilitySnapshot, SingBoxOperation, SingBoxUpdateResponse,
    SingBoxUpdateStatus, SourceObservabilitySnapshot,
};
use crate::network::{DiagnosticWarning, GatewayDiagnosticsSnapshot};
use crate::singbox::SingBoxCheckReport;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayHttpStatusResponse {
    pub lifecycle: GatewayLifecycleState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub gateway_pid: u32,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sing_box_pid: Option<u32>,
    pub network_capture_active: bool,
    #[serde(default)]
    pub recovery: RecoveryObservabilityDto,
    #[serde(default)]
    pub network: NetworkObservabilityDto,
    pub source: SourceObservabilityDto,
    pub cn_ip: CnIpObservabilityDto,
    pub sing_box: SingBoxObservabilityDto,
    pub diagnostics: GatewayDiagnosticsSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_api_ui_url: Option<String>,
}

impl GatewayHttpStatusResponse {
    pub fn from_parts(
        snap: GatewayStatusSnapshot,
        diagnostics: GatewayDiagnosticsSnapshot,
    ) -> Self {
        Self {
            lifecycle: snap.lifecycle,
            last_error: snap.last_error,
            gateway_pid: snap.gateway_pid,
            started_at: snap.started_at,
            sing_box_pid: snap.sing_box_pid,
            network_capture_active: snap.network_capture_active,
            recovery: snap.recovery.into(),
            network: snap.network.into(),
            source: snap.source.into(),
            cn_ip: snap.cn_ip.into(),
            sing_box: snap.sing_box.into(),
            diagnostics,
            clash_api_ui_url: snap.clash_api_ui_url,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecoveryObservabilityDto {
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

impl From<RecoveryObservabilitySnapshot> for RecoveryObservabilityDto {
    fn from(s: RecoveryObservabilitySnapshot) -> Self {
        Self {
            mode: s.mode,
            startup_delay_secs: s.startup_delay_secs,
            in_flight: s.in_flight,
            consecutive_failures: s.consecutive_failures,
            last_attempt_at: s.last_attempt_at,
            next_attempt_at: s.next_attempt_at,
            last_trigger: s.last_trigger,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkObservabilityDto {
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

impl From<NetworkObservabilitySnapshot> for NetworkObservabilityDto {
    fn from(s: NetworkObservabilitySnapshot) -> Self {
        Self {
            enabled: s.enabled,
            watcher_active: s.watcher_active,
            applied_lan_ipv4_cidrs: s.applied_lan_ipv4_cidrs,
            applied_lan_ipv6_cidrs: s.applied_lan_ipv6_cidrs,
            in_flight: s.in_flight,
            last_attempt_at: s.last_attempt_at,
            last_trigger: s.last_trigger,
            last_success_at: s.last_success_at,
            last_applied_at: s.last_applied_at,
            last_outcome: s.last_outcome,
            last_reason: s.last_reason,
            last_nft_updated: s.last_nft_updated,
            last_policy_route_repaired: s.last_policy_route_repaired,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshNetworkDto {
    pub status: RefreshStatus,
    pub message: String,
    pub updated_nft: bool,
    pub policy_route_repaired: bool,
    pub lan_ipv4_cidrs: Vec<String>,
    pub lan_ipv6_cidrs: Vec<String>,
}

impl From<NetworkRefreshTriggerResponse> for RefreshNetworkDto {
    fn from(r: NetworkRefreshTriggerResponse) -> Self {
        Self {
            status: r.status,
            message: r.message,
            updated_nft: r.updated_nft,
            policy_route_repaired: r.policy_route_repaired,
            lan_ipv4_cidrs: r.lan_ipv4_cidrs,
            lan_ipv6_cidrs: r.lan_ipv6_cidrs,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceObservabilityDto {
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

impl From<SourceObservabilitySnapshot> for SourceObservabilityDto {
    fn from(s: SourceObservabilitySnapshot) -> Self {
        Self {
            locator: s.locator,
            kind: s.kind,
            startup_source: s.startup_source,
            startup_fallback_error: s.startup_fallback_error,
            refresh_interval_secs: s.refresh_interval_secs,
            in_flight: s.in_flight,
            last_attempt_at: s.last_attempt_at,
            last_trigger: s.last_trigger,
            last_success_at: s.last_success_at,
            last_applied_at: s.last_applied_at,
            last_outcome: s.last_outcome,
            last_reason: s.last_reason,
            consecutive_failures: s.consecutive_failures,
            schedule_mode: s.schedule_mode,
            next_refresh_at: s.next_refresh_at,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CnIpv6ObservabilityDto {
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

impl From<CnIpv6ObservabilitySnapshot> for CnIpv6ObservabilityDto {
    fn from(s: CnIpv6ObservabilitySnapshot) -> Self {
        Self {
            enabled: s.enabled,
            cidr_count: s.cidr_count,
            configured_sources: s.configured_sources,
            active_source_url: s.active_source_url,
            last_outcome: s.last_outcome,
            last_reason: s.last_reason,
            last_applied_at: s.last_applied_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CnIpObservabilityDto {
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
    pub ipv6: CnIpv6ObservabilityDto,
}

impl From<CnIpObservabilitySnapshot> for CnIpObservabilityDto {
    fn from(s: CnIpObservabilitySnapshot) -> Self {
        Self {
            enabled: s.enabled,
            cidr_count: s.cidr_count,
            configured_sources: s.configured_sources,
            active_source_url: s.active_source_url,
            refresh_interval_secs: s.refresh_interval_secs,
            in_flight: s.in_flight,
            last_attempt_at: s.last_attempt_at,
            last_trigger: s.last_trigger,
            last_success_at: s.last_success_at,
            last_applied_at: s.last_applied_at,
            last_outcome: s.last_outcome,
            last_reason: s.last_reason,
            consecutive_failures: s.consecutive_failures,
            schedule_mode: s.schedule_mode,
            next_refresh_at: s.next_refresh_at,
            ipv6: s.ipv6.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingBoxObservabilityDto {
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

impl From<SingBoxObservabilitySnapshot> for SingBoxObservabilityDto {
    fn from(s: SingBoxObservabilitySnapshot) -> Self {
        Self {
            binary_path: s.binary_path,
            managed: s.managed,
            installed_version: s.installed_version,
            version_spec: s.version_spec,
            asset_target: s.asset_target,
            keep_backup: s.keep_backup,
            has_backup: s.has_backup,
            backup_version: s.backup_version,
            in_flight: s.in_flight,
            last_operation_at: s.last_operation_at,
            last_operation: s.last_operation,
            last_target_version: s.last_target_version,
            last_outcome: s.last_outcome,
            last_reason: s.last_reason,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SingBoxUpdateSettingsDto {
    pub version: String,
    pub auto_download: bool,
    pub keep_backup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub download_mirrors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_base_url: Option<String>,
}

impl Default for SingBoxUpdateSettingsDto {
    fn default() -> Self {
        SingBoxUpdateSettings::default().into()
    }
}

impl From<SingBoxUpdateSettings> for SingBoxUpdateSettingsDto {
    fn from(s: SingBoxUpdateSettings) -> Self {
        Self {
            version: s.version,
            auto_download: s.auto_download,
            keep_backup: s.keep_backup,
            target: s.target,
            download_mirrors: s.download_mirrors,
            api_base_url: s.api_base_url,
        }
    }
}

impl From<SingBoxUpdateSettingsDto> for SingBoxUpdateSettings {
    fn from(d: SingBoxUpdateSettingsDto) -> Self {
        Self {
            version: d.version,
            auto_download: d.auto_download,
            keep_backup: d.keep_backup,
            target: d.target,
            download_mirrors: d.download_mirrors,
            api_base_url: d.api_base_url,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SingBoxSettingsDto {
    pub binary: PathBuf,
    pub source: String,
    pub config_path: PathBuf,
    pub refresh_interval_secs: u64,
    pub hosts_enabled: bool,
    pub hosts_paths: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_api_listen: Option<String>,
    pub update: SingBoxUpdateSettingsDto,
}

impl Default for SingBoxSettingsDto {
    fn default() -> Self {
        SingBoxSettings::default().into()
    }
}

impl From<SingBoxSettings> for SingBoxSettingsDto {
    fn from(s: SingBoxSettings) -> Self {
        Self {
            binary: s.binary,
            source: s.source,
            config_path: s.config_path,
            refresh_interval_secs: s.refresh_interval_secs,
            hosts_enabled: s.hosts_enabled,
            hosts_paths: s.hosts_paths,
            clash_api_listen: s.clash_api_listen,
            update: s.update.into(),
        }
    }
}

impl From<SingBoxSettingsDto> for SingBoxSettings {
    fn from(d: SingBoxSettingsDto) -> Self {
        Self {
            binary: d.binary,
            source: d.source,
            config_path: d.config_path,
            refresh_interval_secs: d.refresh_interval_secs,
            hosts_enabled: d.hosts_enabled,
            hosts_paths: d.hosts_paths,
            clash_api_listen: d.clash_api_listen,
            update: d.update.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkSettingsDto {
    pub enabled: bool,
    pub ipv6: Ipv6Policy,
    pub bypass_cn: bool,
    pub tproxy_port: u16,
    pub dns_port: u16,
    pub mixed_port: u16,
    pub fwmark: u32,
    pub routing_mark: u32,
    pub lan_cidrs: Vec<String>,
    pub lan_ipv6_cidrs: Vec<String>,
    pub docker_cidrs: Vec<String>,
    pub docker_ipv6_cidrs: Vec<String>,
    pub bypass_marks: Vec<MarkMatch>,
    pub dns_bypass_gids: Vec<u32>,
    pub cn_ip_urls: Vec<String>,
    pub cn_ipv6_urls: Vec<String>,
    pub cn_ip_refresh_interval_secs: u64,
    pub rule_priority: u32,
    pub lan: bool,
    pub local: bool,
    pub docker: bool,
    pub tcp: bool,
    pub udp: bool,
    pub ports: PortsFilter,
}

impl Default for NetworkSettingsDto {
    fn default() -> Self {
        NetworkSettings::default().into()
    }
}

impl From<NetworkSettings> for NetworkSettingsDto {
    fn from(s: NetworkSettings) -> Self {
        Self {
            enabled: s.enabled,
            ipv6: s.ipv6,
            bypass_cn: s.bypass_cn,
            tproxy_port: s.tproxy_port,
            dns_port: s.dns_port,
            mixed_port: s.mixed_port,
            fwmark: s.fwmark,
            routing_mark: s.routing_mark,
            lan_cidrs: s.lan_cidrs,
            lan_ipv6_cidrs: s.lan_ipv6_cidrs,
            docker_cidrs: s.docker_cidrs,
            docker_ipv6_cidrs: s.docker_ipv6_cidrs,
            bypass_marks: s.bypass_marks,
            dns_bypass_gids: s.dns_bypass_gids,
            cn_ip_urls: s.cn_ip_urls,
            cn_ipv6_urls: s.cn_ipv6_urls,
            cn_ip_refresh_interval_secs: s.cn_ip_refresh_interval_secs,
            rule_priority: s.rule_priority,
            lan: s.lan,
            local: s.local,
            docker: s.docker,
            tcp: s.tcp,
            udp: s.udp,
            ports: s.ports,
        }
    }
}

impl From<NetworkSettingsDto> for NetworkSettings {
    fn from(d: NetworkSettingsDto) -> Self {
        Self {
            enabled: d.enabled,
            ipv6: d.ipv6,
            bypass_cn: d.bypass_cn,
            tproxy_port: d.tproxy_port,
            dns_port: d.dns_port,
            mixed_port: d.mixed_port,
            fwmark: d.fwmark,
            routing_mark: d.routing_mark,
            lan_cidrs: d.lan_cidrs,
            lan_ipv6_cidrs: d.lan_ipv6_cidrs,
            docker_cidrs: d.docker_cidrs,
            docker_ipv6_cidrs: d.docker_ipv6_cidrs,
            bypass_marks: d.bypass_marks,
            dns_bypass_gids: d.dns_bypass_gids,
            cn_ip_urls: d.cn_ip_urls,
            cn_ipv6_urls: d.cn_ipv6_urls,
            cn_ip_refresh_interval_secs: d.cn_ip_refresh_interval_secs,
            rule_priority: d.rule_priority,
            lan: d.lan,
            local: d.local,
            docker: d.docker,
            tcp: d.tcp,
            udp: d.udp,
            ports: d.ports,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GatewayConfigDto {
    pub enabled: bool,
    #[serde(default)]
    pub startup_delay_secs: u64,
    pub singbox: SingBoxSettingsDto,
    pub network: NetworkSettingsDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_api_ui_url: Option<String>,
}

impl From<GatewayConfig> for GatewayConfigDto {
    fn from(c: GatewayConfig) -> Self {
        Self {
            enabled: c.enabled,
            startup_delay_secs: c.startup_delay_secs,
            singbox: c.singbox.into(),
            network: c.network.into(),
            clash_api_ui_url: c.clash_api_ui_url,
        }
    }
}

impl From<GatewayConfigDto> for GatewayConfig {
    fn from(d: GatewayConfigDto) -> Self {
        Self {
            enabled: d.enabled,
            startup_delay_secs: d.startup_delay_secs,
            singbox: d.singbox.into(),
            network: d.network.into(),
            clash_api_ui_url: d.clash_api_ui_url,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayConfigResponse {
    pub initialized: bool,
    pub config: GatewayConfigDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyGatewayConfigResponse {
    pub updated_nft: bool,
    pub restarted_sing_box: bool,
    pub rolled_back: bool,
    pub warnings: Vec<DiagnosticWarning>,
    pub config: GatewayConfigDto,
    pub message: String,
    pub lifecycle: GatewayLifecycleState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_tier: Option<ConfigChangeTier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestSourceRequest {
    pub source: String,
    #[serde(default)]
    pub binary: Option<PathBuf>,
    #[serde(default)]
    pub hosts_enabled: Option<bool>,
    #[serde(default)]
    pub hosts_paths: Option<Vec<PathBuf>>,
    #[serde(default)]
    pub clash_api_listen: Option<String>,
    #[serde(default)]
    pub network: Option<NetworkSettingsDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestSourceResponse {
    pub ok: bool,
    pub message: String,
    pub fakeip_ipv4: Vec<String>,
    #[serde(default)]
    pub fakeip_ipv6: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_api_port: Option<u16>,
    pub has_sniff_rule: bool,
    pub warnings: Vec<DiagnosticWarning>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewNftRequest {
    pub network: NetworkSettingsDto,
    #[serde(default)]
    pub fakeip_ipv4: Option<Vec<String>>,
    #[serde(default)]
    pub fakeip_ipv6: Option<Vec<String>>,
    #[serde(default)]
    pub clash_api_port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewNftResponse {
    pub ruleset: String,
    pub warnings: Vec<DiagnosticWarning>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayActionDto {
    pub lifecycle: GatewayLifecycleState,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sing_box_pid: Option<u32>,
    pub network_capture_active: bool,
    pub restarted_sing_box: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_tier: Option<ConfigChangeTier>,
}

impl From<GatewayActionResponse> for GatewayActionDto {
    fn from(r: GatewayActionResponse) -> Self {
        Self {
            lifecycle: r.lifecycle,
            message: r.message,
            sing_box_pid: r.sing_box_pid,
            network_capture_active: r.network_capture_active,
            restarted_sing_box: r.restarted_sing_box,
            config_tier: r.config_tier,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OptionalForceRequest {
    pub force: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshSourceDto {
    pub status: RefreshStatus,
    pub message: String,
    pub restarted_sing_box: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sing_box_pid: Option<u32>,
    pub source: String,
}

impl From<RefreshTriggerResponse> for RefreshSourceDto {
    fn from(r: RefreshTriggerResponse) -> Self {
        Self {
            status: r.status,
            message: r.message,
            restarted_sing_box: r.restarted_sing_box,
            sing_box_pid: r.sing_box_pid,
            source: r.source,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshCnIpDto {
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

impl From<CnIpRefreshTriggerResponse> for RefreshCnIpDto {
    fn from(r: CnIpRefreshTriggerResponse) -> Self {
        Self {
            status: r.status,
            message: r.message,
            updated_nft: r.updated_nft,
            cidr_count: r.cidr_count,
            active_source_url: r.active_source_url,
            ipv6_cidr_count: r.ipv6_cidr_count,
            ipv6_active_source_url: r.ipv6_active_source_url,
            ipv6_status: r.ipv6_status,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SingBoxCheckRequest {
    pub version: Option<String>,
    pub binary: Option<PathBuf>,
    pub api_base_url: Option<String>,
    pub target: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SingBoxCheckDto {
    pub binary_path: String,
    pub managed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    pub version_spec: String,
    pub target_version: String,
    pub asset_target: String,
    pub asset_name: String,
    pub up_to_date: bool,
}

impl From<SingBoxCheckReport> for SingBoxCheckDto {
    fn from(r: SingBoxCheckReport) -> Self {
        Self {
            binary_path: r.binary_path,
            managed: r.managed,
            installed_version: r.installed_version,
            version_spec: r.version_spec,
            target_version: r.target_version,
            asset_target: r.asset_target,
            asset_name: r.asset_name,
            up_to_date: r.up_to_date,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SingBoxInstallRequest {
    pub version: Option<String>,
    pub force: bool,
    pub binary: Option<PathBuf>,
    pub download_mirrors: Option<Vec<String>>,
    pub api_base_url: Option<String>,
    pub target: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SingBoxUpdateRequest {
    pub version: Option<String>,
    pub force: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SingBoxUpdateDto {
    pub status: SingBoxUpdateStatus,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_version: Option<String>,
    pub restarted_sing_box: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sing_box_pid: Option<u32>,
}

impl From<SingBoxUpdateResponse> for SingBoxUpdateDto {
    fn from(r: SingBoxUpdateResponse) -> Self {
        Self {
            status: r.status,
            message: r.message,
            previous_version: r.previous_version,
            current_version: r.current_version,
            target_version: r.target_version,
            restarted_sing_box: r.restarted_sing_box,
            sing_box_pid: r.sing_box_pid,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LogsQuery {
    pub source: Option<String>,
    pub level: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogsResponse {
    pub entries: Vec<crate::control::LogEntry>,
}
