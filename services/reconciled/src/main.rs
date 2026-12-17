//! Resource reconciliation daemon serving the resource API over a Unix socket.

#![forbid(unsafe_code)]

extern crate alloc;

use alloc::sync::Arc;
use std::path::Path;

use anyhow::Context as _;
use granola::runtime::notify::Health;
use reconcile_api_unix::Server;
use reconciled::{DEFAULT_RESOURCES_PATH, DEFAULT_SOCKET_PATH, build_api, prepare_socket};

#[granola::service("reconciled")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    notifier.status("Loading resources", Health::Healthy)?;

    let api = build_api(
        Path::new(DEFAULT_RESOURCES_PATH),
        reconcile_api::api::monotonic_now,
    )
    .context("failed to build resource API")?;
    prepare_socket(Path::new(DEFAULT_SOCKET_PATH)).context("failed to prepare resource socket")?;
    let server = Server::bind(DEFAULT_SOCKET_PATH, Arc::new(api))
        .context("failed to bind resource socket")?;

    notifier.status("Serving resource API", Health::Healthy)?;
    notifier.ready()?;

    server.serve().await.context("resource API server failed")?;

    Ok(())
}
