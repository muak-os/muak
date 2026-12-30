//! Provisioning daemon for Muak.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "service output is captured per service by PID 1; the logging facade is pending"
)]

mod cache;
mod check;
mod disk;
mod efi;
mod enrollment;
mod install;
mod ipc;
mod journal;
mod power;
mod profile;
mod reset;
mod secrets;
mod streaming;
mod template;
mod update;

use std::path::Path;

use anyhow::Context as _;
use config::system::CONFIG_PATH;

#[granola_service::service("provisiond")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    update::resolve_pending_config();

    config::init().context("Failed to initialize system configuration")?;

    let is_installed = Path::new(CONFIG_PATH).exists();

    let mut listeners = granola_service::socket::listeners()?;
    let listener = listeners.take("api")?;

    notifier.ready()?;

    if is_installed {
        if cache::available() {
            cache::init();
            cache::enforce();
        } else {
            kmsg::warn!("pull cache filesystem is not btrfs; koci cache GC disabled");
        }

        update::check_and_handle_pending_validation();
    }

    api_http::server::serve_unix(
        listener,
        ipc::handle_request,
        granola_service::signal::shutdown(),
        |message| kmsg::error!("{message}"),
    )
    .await?;

    Ok(())
}
