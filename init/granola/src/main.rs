//! PID 1 supervisor for Muak.

use std::path::Path;

use anyhow::Result;
use granola_api_io::Snapshot;
use granola_unix::{LogReader, Runtime};
use tokio::net::UnixListener;
use tokio::sync::watch;

const API_SOCKET_PATH: &str = "/run/services/granola.sock";

#[tokio::main]
async fn main() -> Result<()> {
    kmsg::init("granola")?;
    kmsg::info!("PID 1 supervisor started");

    let runtime = Runtime::new()?;
    let reader = runtime.logs();
    let status_rx = runtime.status();
    // Logs API server bind failures without taking the supervisor down.
    match granola_unix::bind_listener(Path::new(API_SOCKET_PATH)) {
        Ok(listener) => {
            tokio::spawn(api_server_task(listener, reader, status_rx));
        }
        Err(error) => kmsg::error!("API server error: {error}"),
    }

    runtime.run().await
}

// Logs API server failures without taking the supervisor down.
async fn api_server_task(
    listener: UnixListener,
    reader: LogReader,
    status_rx: watch::Receiver<Snapshot>,
) {
    if let Err(e) = granola_api_http::serve(listener, reader, status_rx).await {
        kmsg::error!("API server error: {e}");
    }
}
