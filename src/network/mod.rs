pub mod cnip;
pub mod cnip_v4;
pub mod cnip_v6;
pub mod diagnostics;
pub mod guard;
pub mod host;
pub mod lan;
pub mod netlink;
pub mod nftables;
pub mod route;

pub use cnip::{
    CN_IP_CANDIDATE_TIMEOUT, CN_IP_META_FILE, CnIpMeta, CnIpRefreshReport, DEFAULT_CN_IP_URL,
    DEFAULT_CN_IP_URLS, LoadedCnIp, cn_ip_content_hash, cn_ip_meta_path, cn_ip_path,
    format_canonical_cn_ip, load_cn_ip, matched_cn_ip_source_url, parse_cn_ip_text,
    read_cn_ip_file, read_cn_ip_meta, refresh_cn_ip, refresh_cn_ip_with_timeout,
    resolve_cn_ip_urls, update_cn_ip, validate_cn_ip_urls, validate_cn_ip_urls_for_field,
    write_cn_ip_file, write_cn_ip_meta,
};
pub use cnip_v6::{
    CN_IPV6_FILE, CN_IPV6_META_FILE, DEFAULT_CN_IPV6_URLS, cn_ipv6_meta_path, cn_ipv6_path,
    load_cn_ipv6, matched_cn_ipv6_source_url, parse_cn_ipv6_text, read_cn_ipv6_file,
    refresh_cn_ipv6, refresh_cn_ipv6_with_timeout, resolve_cn_ipv6_urls, update_cn_ipv6,
    validate_cn_ipv6_urls,
};
pub use diagnostics::{
    CaptureIntentSummary, DiagnosticWarning, GatewayDiagnosticsInput, GatewayDiagnosticsSnapshot,
    collect_gateway_diagnostics, missing_sniff_diagnostic,
};
pub use guard::{
    NetworkGuard, NetworkReconfigureInput, NetworkTopologyApplyOutcome,
    NetworkTopologyRefreshReport, NetworkTopologySnapshot, TopologyRefreshFailure,
    TopologyRefreshPlan, plan_topology_refresh, protected_web_port, refresh_topology_snapshot,
};
pub use host::{
    BridgeNetfilterState, build_bridge_nf_tproxy_warning, build_bridge_nf_tproxy_warning_detailed,
    build_fw4_syn_flood_warning, build_ipv6_forwarding_warning, check_bridge_nf_tproxy_diagnostic,
    check_bridge_nf_tproxy_warning, check_fw4_syn_flood_diagnostic, check_fw4_syn_flood_warning,
    check_ipv6_forwarding_diagnostic, check_ipv6_forwarding_warning, detect_bridge_nf_tproxy_risk,
    detect_bridge_nf_tproxy_risk_for_policy, detect_fw4_syn_flood_risk,
    detect_ipv6_forwarding_disabled, is_sysctl_enabled, parse_group_gid, resolve_dns_bypass_gids,
    should_relax_rp_filter,
};
pub use lan::{
    baseline_lan_ipv6_cidrs, canonicalize_cidr, canonicalize_cidrs, cidr_sets_equal,
    fallback_lan_cidrs, parse_ipv6_lan_cidrs, parse_scope_link_cidrs, resolve_lan_cidrs,
    resolve_lan_cidrs_strict, resolve_lan_ipv6_cidrs, resolve_lan_ipv6_cidrs_strict,
};
pub use netlink::{
    NETLINK_DEBOUNCE_DELAY, NETLINK_MAX_WAIT, NETLINK_SUPPRESS_COOLDOWN, NetlinkDebouncer,
    NetlinkRecvError, NetlinkWatcher,
};
pub use nftables::{NftablesManager, ResolvedNetworkAssets};
pub use route::{
    check_policy_routing, parse_fwmark_token, policy_route_table_intact,
    policy_route_table_ipv6_intact, policy_rules_intact,
};
