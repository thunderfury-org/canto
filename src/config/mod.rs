pub mod cidr;
pub mod overlay;
pub mod runtime;
pub mod settings;
pub mod source;
pub mod validator;

pub use cidr::{is_ipv4_cidr, is_ipv6_cidr, validate_ipv4_cidrs, validate_ipv6_cidrs};
pub use overlay::{
    OverlayOptions, RuntimeNetworkHints, apply_runtime_overlay, extract_runtime_network_hints,
    has_sniff_rule, load_source, parse_listen_port, write_runtime_config,
};
pub use runtime::RuntimeConfigEngine;
pub use settings::{
    COMMON_PORTS, CantoSettings, MarkMatch, NetworkSettings, PortsFilter, Settings,
    SingBoxSettings, WebSettings, parse_mark_match, parse_u32_mark,
};
pub use source::{
    HttpFetcher, RefreshOutcome, SourceFetcher, SourceLocator, source_cache_path,
    write_source_cache,
};
pub use validator::{ConfigValidator, NoopValidator, SingBoxValidator};
