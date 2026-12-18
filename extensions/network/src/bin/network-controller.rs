//! Network extension controller watching Link resources.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use anyhow::Context as _;
use granola::runtime::notify::Health;
use network_extension::app;
use network_extension::app::controller::Reconciler;
use reconcile_runtime::{clock, controller};

#[granola::service("network-controller")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> anyhow::Result<()> {
    notifier.status("Resolving Link kind", Health::Healthy)?;
    let socket = app::socket_path();
    let kind = app::resolve_link(&socket)
        .await
        .with_context(|| format!("failed to resolve Link kind via {}", socket.display()))?;
    let _handle = controller::spawn(
        socket,
        vec![kind],
        controller::Config::default(),
        clock::TokioTimer::new(),
        Reconciler::new(),
    );
    notifier.ready()?;
    core::future::pending::<()>().await;

    Ok(())
}
