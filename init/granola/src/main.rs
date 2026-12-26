//! PID 1 supervisor for Muak.

use std::path::Path;

use anyhow::Result;
use granola_api_io::Snapshot;
use granola_unix::{LogReader, Runtime};
use tokio::sync::watch;

const GRPC_SOCKET_PATH: &str = "/run/services/granola.sock";

#[tokio::main]
async fn main() -> Result<()> {
    kmsg::init("granola")?;
    kmsg::info!("PID 1 supervisor started");

    let runtime = Runtime::new()?;
    let reader = runtime.logs();
    let status_rx = runtime.status();

    tokio::spawn(grpc_server_task(reader, status_rx));

    runtime.run().await
}

// Logs gRPC server failures without taking the supervisor down.
async fn grpc_server_task(reader: LogReader, status_rx: watch::Receiver<Snapshot>) {
    if let Err(e) = granola_api_grpc::serve(Path::new(GRPC_SOCKET_PATH), reader, status_rx).await {
        kmsg::error!("gRPC server error: {e}");
    }
}
