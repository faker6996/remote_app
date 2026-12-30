use std::net::SocketAddr;
use std::time::Duration;

use rd_signaling::{router, AppState, Config};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

/// Open connections get this long to finish when the server stops
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::main]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("rd_signaling=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    // For the health check of Docker, whose image has no other programs
    let result = if std::env::args().any(|a| a == "--check") { check().await } else { run().await };
    if let Err(e) = result {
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

/// Ask the server that runs here whether it works
async fn check() -> Result<(), String> {
    let ask = async {
        let mut stream = TcpStream::connect(("127.0.0.1", Config::from_env()?.bind.port())).await?;
        stream.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await?;
        Ok::<_, Box<dyn std::error::Error>>(reply)
    };
    match tokio::time::timeout(Duration::from_secs(3), ask).await {
        Ok(Ok(reply)) if reply.starts_with("HTTP/1.1 200") => Ok(()),
        Ok(Ok(reply)) => Err(format!("Unexpected reply: {}", reply.lines().next().unwrap_or_default())),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("No reply".into()),
    }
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
