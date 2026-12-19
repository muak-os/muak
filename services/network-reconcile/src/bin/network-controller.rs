//! Generic network reconcile controller watching registered resource kinds.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use anyhow::Context as _;
use granola::runtime::notify::Health;
use network_reconcile::{app, registry};
use reconcile_runtime::{clock, controller};

#[granola::service("network-controller")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> anyhow::Result<()> {
    notifier.status("Resolving supported kinds", Health::Healthy)?;
    let socket = app::socket_path();
    let dispatcher = registry::controller();
    let selectors: Vec<_> = dispatcher.selectors().collect();
    let kinds = app::resolve_kinds(&socket, &selectors)
        .await
        .with_context(|| {
            format!(
                "failed to resolve controller kinds via {}",
                socket.display()
            )
        })?;
    let _handle = controller::spawn(
        socket,
        kinds,
        controller::Config::default(),
        clock::TokioTimer::new(),
        dispatcher,
    );
    notifier.ready()?;
    core::future::pending::<()>().await;

    Ok(())
}
