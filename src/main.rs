use clap::Parser;
use tracing::{Level, error};
use tracing_subscriber::FmtSubscriber;

use canto::cli::{
    Cli, Commands, handle_clean_network, handle_config, handle_refresh, handle_run, handle_singbox,
    handle_status,
};
use canto::config::Settings;
use canto::error::Result;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    init_tracing(cli.verbose);

    if let Err(e) = run_app(cli).await {
        error!("{e}");
        std::process::exit(1);
    }
}

fn init_tracing(verbose: u8) {
    let level = match verbose {
        0 => Level::INFO,
        1 => Level::DEBUG,
        _ => Level::TRACE,
    };

    let subscriber = FmtSubscriber::builder()
        .with_max_level(level)
        .with_target(false)
        .with_thread_ids(false)
        .with_writer(std::io::stderr)
        .finish();

    let _ = tracing::subscriber::set_global_default(subscriber);
}

async fn run_app(cli: Cli) -> Result<()> {
    let mut settings = Settings::load(cli.config.as_deref())?;

    if let Commands::Run(ref args) = cli.command
        && args.gateway_web
    {
        settings.web.enabled = true;
        settings.web.gateway = true;
    }
    settings.validate()?;

    match cli.command {
        Commands::Run(args) => handle_run(args, settings).await,
        Commands::Status => handle_status(settings).await,
        Commands::Refresh(args) => handle_refresh(args, settings).await,
        Commands::Config(cmd) => handle_config(cmd, settings).await,
        Commands::Singbox(cmd) => handle_singbox(cmd, settings).await,
        Commands::CleanNetwork => handle_clean_network(settings),
    }
}
