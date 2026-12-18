//! Network extension executor converging Link resources into the kernel.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use anyhow::Context as _;
use granola::runtime::notify::Health;
use network_extension::app;
use network_extension::app::executor::Converger;
use network_extension::link::rtnetlink::NetlinkBackend;
use reconcile_runtime::{clock, executor};

#[granola::service("network-executor")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> anyhow::Result<()> {
    let backend = NetlinkBackend::new().context("failed to open netlink backend")?;
    notifier.status("Resolving Link kind", Health::Healthy)?;
    let socket = app::socket_path();
    let kind = app::resolve_link(&socket)
        .await
        .with_context(|| format!("failed to resolve Link kind via {}", socket.display()))?;
    let _handle = executor::spawn(
        socket,
        vec![kind],
        executor::Config::default(),
        clock::TokioTimer::new(),
        Converger::new(backend),
    );
    notifier.ready()?;
    core::future::pending::<()>().await;

    Ok(())
}
