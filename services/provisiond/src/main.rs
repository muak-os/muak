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
use granola_service::{signal, socket};
use tonic::transport::Server;

#[granola_service::service("provisiond")]
#[tokio::main]
async fn main(notifier: NotifyClient) -> Result<()> {
    update::resolve_pending_config();

    config::init().context("Failed to initialize system configuration")?;

    let is_installed = Path::new(config::system::CONFIG_PATH).exists();

    let stream = tokio_stream::wrappers::UnixListenerStream::new(socket::listener()?);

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

    Server::builder()
        .add_service(ipc::auth::service())
        .add_service(ipc::provision::service())
        .add_service(ipc::security::service())
        .add_service(ipc::version::service())
        .serve_with_incoming_shutdown(stream, signal::shutdown())
        .await?;

    Ok(())
}
