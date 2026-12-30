use std::net::SocketAddr;
use std::time::Duration;

use rd_signaling::{router, AppState, Config};
use tokio::net::TcpListener;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

/// Open connections get this long to finish when the server stops
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::main]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("rd_signaling=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    if let Err(e) = run().await {
        error!("{e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let config = Config::from_env()?;
    let address = config.bind;
    let listener = TcpListener::bind(address).await.map_err(|e| format!("Cannot listen on {address}: {e}"))?;
    info!("Listening on {address}");

    let state = AppState::new(config);
    let stop = state.stop.clone();
    let service = router(state).into_make_service_with_connect_info::<SocketAddr>();
    let server = axum::serve(listener, service).with_graceful_shutdown(stop.clone().cancelled_owned());
    let mut server = tokio::spawn(async move { server.await });

    tokio::select! {
        _ = stop_signal() => {}
        result = &mut server => return result.map_err(|e| e.to_string())?.map_err(|e| e.to_string()),
    }
    info!("Stopping");
    stop.cancel();
    let _ = tokio::time::timeout(STOP_TIMEOUT, server).await;
    Ok(())
}

/// Ctrl+C, or the request to stop that systemd and Docker send
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
