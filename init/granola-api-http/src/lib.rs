//! HTTP/2 JSON transport exposing the granola API over a Unix socket.

#![warn(missing_docs)]

mod log;
mod routes;
mod service;

extern crate alloc;

use alloc::sync::Arc;

use anyhow::{Error as AnyhowError, Result};
use granola_api_io::{Snapshot, Source};
use tokio::net::UnixListener;
use tokio::sync::watch;

use crate::routes::Router;

/// Serves the granola HTTP/2 JSON API on `listener` until the server stops.
///
/// # Errors
///
/// Returns an error when the HTTP/2 listener fails.
pub async fn serve<R>(
    listener: UnixListener,
    reader: R,
    status: watch::Receiver<Snapshot>,
) -> Result<()>
where
    R: Source + Send + Sync + 'static,
{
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
