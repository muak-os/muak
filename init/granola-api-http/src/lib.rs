//! HTTP/2 JSON transport exposing the granola API over a Unix socket.

#![warn(missing_docs)]

mod log;
mod routes;
mod service;

extern crate alloc;

use alloc::sync::Arc;
use std::path::Path;

use anyhow::{Error as AnyhowError, Result};
use granola_api_io::{Snapshot, Source};
use tokio::net::UnixListener;
use tokio::sync::watch;

use crate::routes::Router;

/// Serves the granola HTTP/2 JSON API on `socket_path` until the server stops.
///
/// # Errors
///
/// Returns an error when a stale socket cannot be removed, the socket cannot
/// be bound, or the HTTP/2 listener fails.
pub async fn serve<R>(
    socket_path: &Path,
    reader: R,
    status: watch::Receiver<Snapshot>,
) -> Result<()>
where
    R: Source + Send + Sync + 'static,
{
    if socket_path.exists() {
        std::fs::remove_file(socket_path)?;
    }

    let listener = UnixListener::bind(socket_path)?;
    let routes = Arc::new(Router::new(reader, status));

    api_http::server::serve_unix(
        listener,
        move |request| {
            let routes = Arc::clone(&routes);

            async move { routes.handle(request).await }
        },
        core::future::pending::<()>(),
        |message| kmsg::error!("granola API server error: {message}"),
    )
    .await
    .map_err(AnyhowError::new)
}
