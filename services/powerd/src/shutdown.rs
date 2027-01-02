//! Shutdown endpoint implementation.

use core::time::Duration;

use api_http::body::Body;
use hyper::Response;
use rustix::system::RebootCommand;

/// Handles a shutdown request by scheduling a power-off after one second.
pub(crate) fn handle() -> Response<Body> {
    schedule();
    api_http::json::no_content()
}

fn schedule() {
    tokio::spawn(async move {
        kmsg::info!("System will power off in 1 seconds...");
        tokio::time::sleep(Duration::from_secs(1)).await;

        kmsg::info!("power off now...");
        drop(
            tokio::task::spawn_blocking(move || {
                rustix::fs::sync();
                let _result = rustix::system::reboot(RebootCommand::PowerOff);
            })
            .await,
        );
    });
}
