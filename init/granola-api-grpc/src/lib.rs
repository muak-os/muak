//! gRPC transport exposing the granola API over a Unix socket.

#![warn(missing_docs)]

mod log;
mod process;
mod proto;
mod state;

use std::path::Path;

use anyhow::Result;
use granola_api::log::Source;
use granola_api::service::Snapshot;
use tokio::net::UnixListener;
use tokio::sync::watch;
use tokio_stream::wrappers::UnixListenerStream;
use tonic::transport::Server;

/// Serves the granola gRPC API on `socket_path` until the server stops.
///
/// # Errors
///
/// Returns an error when a stale socket cannot be removed, the socket cannot
/// be bound, or the transport stops with an error.
pub async fn serve<L>(
    socket_path: &Path,
    reader: L,
    status: watch::Receiver<Snapshot>,
) -> Result<()>
where
    L: Source + Send + Sync + 'static,
{
    if socket_path.exists() {
        std::fs::remove_file(socket_path)?;
    }

    let listener = UnixListener::bind(socket_path)?;

    Server::builder()
        .add_service(process::service())
        .add_service(log::service(reader))
        .add_service(state::service(status))
        .serve_with_incoming(UnixListenerStream::new(listener))
        .await?;

    Ok(())
}
