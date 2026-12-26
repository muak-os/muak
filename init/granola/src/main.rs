//! PID 1 supervisor for Muak.

extern crate alloc;

mod cgroup;
mod confinement;
mod loader;
mod supervisor;

use std::path::Path;

use anyhow::{Context as _, Result};
use granola_api_grpc::model::Snapshot;
use supervisor::logger::LogReader;
use supervisor::{Supervisor, status};
use tokio::sync::watch;

const GRPC_SOCKET_PATH: &str = "/run/services/granola.sock";

#[tokio::main]
async fn main() -> Result<()> {
    kmsg::init("granola")?;
    kmsg::info!("PID 1 supervisor started");

    cgroup::setup().context("Failed to set up cgroups")?;

    let env = std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect();

    let services = loader::load(&env).context("Failed to load service definitions")?;

    let (writer, reader, actor) = supervisor::logger::create();

    tokio::spawn(actor.run());

    supervisor::logger::sources::kmsg(&writer);

    let (status, status_rx) = status::channel();
    let mut supervisor = Supervisor::new(services, writer, status)?;

    tokio::spawn(grpc_server_task(reader, status_rx));

    supervisor.run().await
}

// Logs gRPC server failures without taking the supervisor down.
async fn grpc_server_task(reader: LogReader, status_rx: watch::Receiver<Snapshot>) {
    if let Err(e) = granola_api_grpc::serve(Path::new(GRPC_SOCKET_PATH), reader, status_rx).await {
        kmsg::error!("gRPC server error: {e}");
    }
}
