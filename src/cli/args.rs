use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "canto",
    author = "thunderfury-org",
    version,
    about = "A lightweight transparent proxy and configuration orchestrator for sing-box",
    long_about = None
)]
pub struct Cli {
    /// Custom path to canto configuration file (defaults to canto.toml or /etc/canto/canto.toml)
    #[arg(short, long, global = true, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Verbose logging level (-v, -vv)
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub verbose: u8,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Run canto in foreground, managing sing-box and transparent proxy rules
    Run(RunArgs),

    /// Query the current status of sing-box and network rules
    Status,

    /// Trigger an immediate refresh on the running canto gateway via control socket
    Refresh(RefreshArgs),

    /// Configuration management utilities
    #[command(subcommand)]
    Config(ConfigCommands),

    /// Manage the gateway sing-box binary (check, install, update, rollback)
    #[command(subcommand)]
    Singbox(SingboxCommands),

    /// Emergency flush of all canto network rules and route policies
    CleanNetwork,
}

#[derive(Subcommand, Debug)]
pub enum SingboxCommands {
    /// Check local and upstream sing-box binary versions (read-only, zero disk writes)
    Check {
        /// Optional version constraint override (e.g., 1.14, latest, 1.14.9)
        #[arg(long)]
        version: Option<String>,
    },

    /// Download, verify, and install the sing-box binary offline (refuses if gateway is running)
    Install {
        /// Optional version constraint override (e.g., 1.14, latest, 1.14.9)
        #[arg(long)]
        version: Option<String>,

        /// Re-download and reinstall even if the target version is already installed
        #[arg(long)]
        force: bool,

        /// Skip running `<staging> check -c <config_path>` when runtime config exists
        #[arg(long)]
        skip_config_check: bool,
    },

    /// Safely update the sing-box binary on the running gateway via control socket
    Update {
        /// Optional version constraint override (e.g., 1.14, latest, 1.14.9)
        #[arg(long)]
        version: Option<String>,

        /// Re-download and switch even if the target version is already installed
        #[arg(long)]
        force: bool,
    },

    /// Roll back to the preserved `<binary>.prev` backup
    Rollback {
        /// Perform rollback directly on disk while the gateway is stopped
        #[arg(long)]
        offline: bool,
    },
}

#[derive(Args, Debug)]
pub struct RunArgs {
    /// Skip applying network routing and firewall rules (run in pure proxy mode)
    #[arg(long)]
    pub no_network: bool,

    /// Force-enable the built-in Gateway Console Web UI ([web].enabled=true, [web].gateway=true)
    #[arg(long)]
    pub gateway_web: bool,
}

#[derive(Args, Debug)]
pub struct RefreshArgs {
    /// Target to refresh on the running gateway
    #[arg(value_enum, default_value_t = RefreshTarget::Source)]
    pub target: RefreshTarget,

    /// Skip HTTP conditional request headers (If-None-Match / If-Modified-Since)
    #[arg(long)]
    pub force: bool,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshTarget {
    /// Refresh the gateway source configuration
    Source,
    /// Refresh the CN IP bypass list (cn_ip.txt)
    CnIp,
    /// Re-probe LAN CIDRs, check table 167 policy routing, and repair nftables rules if needed
    Network,
}

#[derive(Subcommand, Debug)]
pub enum ConfigCommands {
    /// Load source JSON, overlay inbounds, and write the runtime config
    Generate {
        /// Output path for the runtime config.json
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Validate the current sing-box configuration syntax using `sing-box check`
    Check {
        /// Path to config.json to check
        #[arg(short, long)]
        config: Option<PathBuf>,
    },

    /// Initialize a default canto.toml in the current directory or specified path
    Init {
        /// Target path to write default canto.toml
        #[arg(short, long, default_value = "canto.toml")]
        path: PathBuf,
    },

    /// Print the generated nftables ruleset, including resolved LAN CIDRs
    DumpNft,

    /// Download and atomically update work_dir/cn_ip.txt
    UpdateCnIp {
        /// Skip HTTP conditional request headers (If-None-Match / If-Modified-Since)
        #[arg(long)]
        force: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_refresh_and_update_cn_ip_cli_args() {
        let default_refresh = Cli::try_parse_from(["canto", "refresh"]).unwrap();
        let Commands::Refresh(args) = default_refresh.command else {
            panic!("expected Refresh");
        };
        assert_eq!(args.target, RefreshTarget::Source);
        assert!(!args.force);

        let cn_refresh = Cli::try_parse_from(["canto", "refresh", "cn-ip"]).unwrap();
        let Commands::Refresh(args) = cn_refresh.command else {
            panic!("expected Refresh");
        };
        assert_eq!(args.target, RefreshTarget::CnIp);
        assert!(!args.force);

        let cn_refresh_force =
            Cli::try_parse_from(["canto", "refresh", "cn-ip", "--force"]).unwrap();
        let Commands::Refresh(args) = cn_refresh_force.command else {
            panic!("expected Refresh");
        };
        assert_eq!(args.target, RefreshTarget::CnIp);
        assert!(args.force);

        let net_refresh = Cli::try_parse_from(["canto", "refresh", "network"]).unwrap();
        let Commands::Refresh(args) = net_refresh.command else {
            panic!("expected Refresh");
        };
        assert_eq!(args.target, RefreshTarget::Network);
        assert!(!args.force);

        let net_refresh_force =
            Cli::try_parse_from(["canto", "refresh", "network", "--force"]).unwrap();
        let Commands::Refresh(args) = net_refresh_force.command else {
            panic!("expected Refresh");
        };
        assert_eq!(args.target, RefreshTarget::Network);
        assert!(args.force);

        let offline_update = Cli::try_parse_from(["canto", "config", "update-cn-ip"]).unwrap();
        let Commands::Config(ConfigCommands::UpdateCnIp { force }) = offline_update.command else {
            panic!("expected UpdateCnIp");
        };
        assert!(!force);

        let offline_update_force =
            Cli::try_parse_from(["canto", "config", "update-cn-ip", "--force"]).unwrap();
        let Commands::Config(ConfigCommands::UpdateCnIp { force }) = offline_update_force.command
        else {
            panic!("expected UpdateCnIp");
        };
        assert!(force);
    }

    #[test]
    fn test_parse_singbox_cli_args() {
        let check = Cli::try_parse_from(["canto", "singbox", "check"]).unwrap();
        let Commands::Singbox(SingboxCommands::Check { version }) = check.command else {
            panic!("expected Singbox::Check");
        };
        assert!(version.is_none());

        let check_ver =
            Cli::try_parse_from(["canto", "singbox", "check", "--version", "1.14.9"]).unwrap();
        let Commands::Singbox(SingboxCommands::Check { version }) = check_ver.command else {
            panic!("expected Singbox::Check");
        };
        assert_eq!(version.as_deref(), Some("1.14.9"));

        let install = Cli::try_parse_from([
            "canto",
            "singbox",
            "install",
            "--version",
            "latest",
            "--force",
            "--skip-config-check",
        ])
        .unwrap();
        let Commands::Singbox(SingboxCommands::Install {
            version,
            force,
            skip_config_check,
        }) = install.command
        else {
            panic!("expected Singbox::Install");
        };
        assert_eq!(version.as_deref(), Some("latest"));
        assert!(force);
        assert!(skip_config_check);

        let update =
            Cli::try_parse_from(["canto", "singbox", "update", "--version", "1.14", "--force"])
                .unwrap();
        let Commands::Singbox(SingboxCommands::Update { version, force }) = update.command else {
            panic!("expected Singbox::Update");
        };
        assert_eq!(version.as_deref(), Some("1.14"));
        assert!(force);

        let rollback_online = Cli::try_parse_from(["canto", "singbox", "rollback"]).unwrap();
        let Commands::Singbox(SingboxCommands::Rollback { offline }) = rollback_online.command
        else {
            panic!("expected Singbox::Rollback");
        };
        assert!(!offline);

        let rollback_offline =
            Cli::try_parse_from(["canto", "singbox", "rollback", "--offline"]).unwrap();
        let Commands::Singbox(SingboxCommands::Rollback { offline }) = rollback_offline.command
        else {
            panic!("expected Singbox::Rollback");
        };
        assert!(offline);

        let run_gw =
            Cli::try_parse_from(["canto", "run", "--gateway-web", "--no-network"]).unwrap();
        let Commands::Run(args) = run_gw.command else {
            panic!("expected Run");
        };
        assert!(args.gateway_web);
        assert!(args.no_network);
    }
}
