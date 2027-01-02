//! Reboot endpoint implementation.

use core::time::Duration;

use api_http::body::Body;
use hyper::Response;
use rustix::system::RebootCommand;

/// Handles a reboot request by scheduling a reboot after one second.
pub(crate) fn handle() -> Response<Body> {
    schedule();
    api_http::json::no_content()
}

fn schedule() {
    tokio::spawn(async move {
        kmsg::info!("System will reboot in 1 seconds...");
        tokio::time::sleep(Duration::from_secs(1)).await;

        kmsg::info!("reboot now...");
        drop(
            tokio::task::spawn_blocking(move || {
                rustix::fs::sync();
                let _result = rustix::system::reboot(RebootCommand::Restart);
            })
            .await,
        );
    });
}
