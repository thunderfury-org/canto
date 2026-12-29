use std::fs;
use tracing::{error, info, warn};

use crate::cli::RunArgs;
use crate::config::Settings;
use crate::control::{BoundControlSocket, control_socket_path};
use crate::error::{CantoError, Result};
use crate::network::protected_web_port;
use crate::supervisor::{GatewayRuntime, GatewayRuntimeOptions};
use crate::web::WebServer;

pub async fn handle_run(args: RunArgs, settings: Settings) -> Result<()> {
    info!("Starting canto orchestrator");

    fs::create_dir_all(&settings.canto.work_dir)?;

    // Pure Web Studio mode: no gateway console, no gateway.json, no canto.sock.
    if settings.web.enabled && settings.web.studio && !settings.web.gateway {
        info!("canto running in pure Web Studio mode");
        if settings.web.admin_token.trim().is_empty() {
            warn!(
                "Web Studio admin_token is empty; set [web].admin_token or CANTO_ADMIN_TOKEN to allow login"
            );
        }
        let web_server = WebServer::new(settings.web.clone(), settings.canto.work_dir.clone());
        web_server.run().await?;
        info!("canto shutdown complete");
        return Ok(());
    }

    // Exclusively claim canto.sock before touching config.json or nftables so a
    // concurrent second instance never races past startup checks and tears down
    // the live instance's rules on exit.
    let socket_path = control_socket_path(&settings.canto.work_dir);
    let bound_control = BoundControlSocket::bind(socket_path).await?;

    let mut opts = GatewayRuntimeOptions::new(
        settings.canto.work_dir.clone(),
        settings.web.enabled && settings.web.gateway,
        args.no_network,
    );
    opts.web_port = protected_web_port(&settings.web);

    let (runtime, control_handle) = GatewayRuntime::init(opts)?;

    // Bind Web server before spawning the control server task so any port bind
    // failure unwinds `bound_control` synchronously and removes canto.sock.
    let bound_web = if settings.web.enabled {
        let web_server = WebServer::new(settings.web.clone(), settings.canto.work_dir.clone())
            .with_gateway(control_handle.clone());
        Some(web_server.bind().await?)
    } else {
        None
    };

    let control_server = bound_control.into_server(control_handle);
    let (control_shutdown_tx, control_shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let mut control_task = tokio::spawn(async move {
        control_server
            .run_with_signal(async {
                let _ = control_shutdown_rx.await;
            })
            .await
    });

    let (web_shutdown_tx, web_shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let web_task = bound_web.map(|bound_server| {
        tokio::spawn(async move {
            bound_server
                .run_with_signal(async {
                    let _ = web_shutdown_rx.await;
                })
                .await
        })
    });

    let runtime_fut = runtime.run();
    let run_res = if let Some(mut task) = web_task {
        tokio::select! {
            res = runtime_fut => {
                let _ = web_shutdown_tx.send(());
                match (&mut task).await {
                    Ok(Err(e)) => error!("Web server error on exit: {e}"),
                    Err(e) => warn!("Web server task join error: {e}"),
                    Ok(Ok(())) => {}
                }
                res
            }
            web_join_res = &mut task => {
                match web_join_res {
                    Ok(Err(e)) => Err(e),
                    Err(e) => Err(CantoError::Web(format!("Web server task panicked: {e}"))),
                    Ok(Ok(())) => Err(CantoError::Web("Web server exited unexpectedly".to_string())),
                }
            }
        }
    } else {
        runtime_fut.await
    };

    let _ = control_shutdown_tx.send(());
    match (&mut control_task).await {
        Ok(Err(e)) => warn!("Gateway control socket error on exit: {e}"),
        Err(e) => warn!("Gateway control socket join error: {e}"),
        Ok(Ok(())) => {}
    }

    run_res?;
    info!("canto shutdown complete");
    Ok(())
}
