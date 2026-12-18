//! Generic runtime-defined resource daemon entry point.

#![forbid(unsafe_code)]

extern crate alloc;

use alloc::sync::Arc;

use anyhow::Context as _;
use granola::runtime::notify::Health;
use reconcile_api_unix::server::Server;
use reconciled::Config;

#[granola::service("reconciled")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    notifier.status("Loading resources", Health::Healthy)?;

    let config = Config::from_env();
    let api = reconciled::build_api(&config).context("failed to build resource API")?;
    reconciled::prepare_socket(&config.socket_path)
        .with_context(|| format!("failed to prepare socket {}", config.socket_path.display()))?;
    let server = Server::bind(&config.socket_path, Arc::new(api))
        .with_context(|| format!("failed to bind socket {}", config.socket_path.display()))?;

    notifier.status("Serving resource API", Health::Healthy)?;
    notifier.ready()?;

    server.serve().await.context("resource API server failed")?;

    Ok(())
}
