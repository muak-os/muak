//! Resource reconciliation daemon.

#![forbid(unsafe_code)]

use core::time::Duration;
use std::path::Path;

use granola::runtime::notify::Health;
use granola::runtime::signal::shutdown;
use reconciled::load::RESOURCES_PATH;
use reconciled::service::{Reconciled, SOCKET_PATH};
use tokio::time::sleep;

const TICK_INTERVAL: Duration = Duration::from_millis(100);

#[granola::service("reconciled")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    notifier.status("Loading resources", Health::Healthy)?;
    let mut service = Reconciled::start(RESOURCES_PATH.as_ref())?;
    let api = service.api();
    let mut server =
        tokio::spawn(
            async move { reconcile_api::server::serve(Path::new(SOCKET_PATH), api).await },
        );
    await_socket().await;
    notifier.status("Resource API ready", Health::Healthy)?;
    notifier.ready()?;
    let stop = shutdown();
    tokio::pin!(stop);
    loop {
        tokio::select! {
            () = &mut stop => break,
            outcome = &mut server => {
                outcome??;
                break;
            }
            () = sleep(TICK_INTERVAL) => service.tick()?,
        }
    }
    service.shutdown(server)?;
    Ok(())
}

async fn await_socket() {
    for _attempt in 0_u32..100_u32 {
        if Path::new(SOCKET_PATH).exists() {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
}
