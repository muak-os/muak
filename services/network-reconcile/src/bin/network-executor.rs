//! Generic network reconcile executor converging registered resource kinds.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use anyhow::Context as _;
use granola::runtime::notify::Health;
use network_reconcile::backend::rtnetlink::NetlinkBackend;
use network_reconcile::{app, registry};
use reconcile_runtime::{clock, executor};

#[granola::service("network-executor")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> anyhow::Result<()> {
    let backend = NetlinkBackend::new().context("failed to open netlink backend")?;
    notifier.status("Resolving supported kinds", Health::Healthy)?;
    let socket = app::socket_path();
    let dispatcher = registry::executor(backend);
    let selectors: Vec<_> = dispatcher.selectors().collect();
    let kinds = app::resolve_kinds(&socket, &selectors)
        .await
        .with_context(|| format!("failed to resolve executor kinds via {}", socket.display()))?;
    let _handle = executor::spawn(
        socket,
        kinds,
        executor::Config::default(),
        clock::TokioTimer::new(),
        dispatcher,
    );
    notifier.ready()?;
    core::future::pending::<()>().await;

    Ok(())
}
