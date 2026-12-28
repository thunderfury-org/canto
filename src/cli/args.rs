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

    /// Emergency flush of all canto network rules and route policies
    CleanNetwork,
}

#[derive(Args, Debug)]
pub struct RunArgs {
    /// Skip applying network routing and firewall rules (run in pure proxy mode)
    #[arg(long)]
    pub no_network: bool,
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
}
