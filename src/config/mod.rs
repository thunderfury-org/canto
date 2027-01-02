pub mod cidr;
pub mod gateway;
pub mod overlay;
pub mod runtime;
pub mod settings;
pub mod source;
pub mod validator;

pub use cidr::{
    is_ipv4_cidr, is_ipv6_cidr, normalize_ipv6_cidr, validate_ipv4_cidrs, validate_ipv6_cidrs,
};
pub use gateway::{
    GATEWAY_CONFIG_FILE, GatewayConfig, gateway_config_path, load_gateway_config,
    require_gateway_config, save_gateway_config,
};
pub use overlay::{
    OverlayOptions, RuntimeNetworkHints, apply_runtime_overlay, extract_runtime_network_hints,
    has_sniff_rule, load_source, parse_listen_port, read_runtime_json, write_runtime_config,
};
pub use runtime::{RuntimeConfigEngine, StagedCandidateConfig};
pub use settings::{
    COMMON_PORTS, CantoSettings, Ipv6Policy, MarkMatch, NetworkSettings, PortsFilter, Settings,
    SingBoxSettings, SingBoxUpdateSettings, WebSettings, parse_mark_match, parse_u32_mark,
};
pub use source::{
    ConditionalFetchResult, FetchCondition, HttpFetcher, HttpValidators, InitialConfigReport,
    RefreshOutcome, RefreshReport, RefreshStatus, SOURCE_CACHE_FILE, SOURCE_CACHE_META_FILE,
    SourceCacheMeta, SourceFetcher, SourceLocator, SourceLocatorKind, StartupLoadSource,
    read_source_cache_meta, source_cache_meta_path, source_cache_path, write_source_cache,
    write_source_cache_meta,
};
pub use validator::{ConfigValidator, NoopValidator, SingBoxValidator};
