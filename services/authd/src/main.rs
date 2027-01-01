//! Authentication daemon for Muak.

#![expect(
    clippy::print_stdout,
    reason = "service output is captured per service by PID 1; the logging facade is pending"
)]

mod enrollment;
mod ipc;

use anyhow::Context as _;

#[granola_service::service("authd")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    config::init().context("Failed to initialize system configuration")?;

    let mut listeners = granola_service::socket::listeners()?;
    let listener = listeners.take("api")?;

    notifier.ready()?;

    api_http::server::serve_unix(
        listener,
        ipc::handle_request,
        granola_service::signal::shutdown(),
        |message| kmsg::error!("{message}"),
    )
    .await?;

    Ok(())
}
