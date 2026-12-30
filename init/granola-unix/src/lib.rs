//! Unix runtime adapter and event driver for granola services.

#![warn(missing_docs)]

extern crate alloc;

mod cgroup;
mod confinement;
mod driver;
mod loader;
mod logger;
mod notify;
mod reaper;
mod socket;
mod spawner;
mod status;

use std::path::Path;

use anyhow::{Context as _, Result};
use driver::Driver;
use granola_api_io::{Entry, Snapshot, Source};
use logger::LogCommand;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

/// Unix runtime wiring supervisor state to OS resources.
pub struct Runtime {
    driver: Driver,
    reader: LogReader,
    status_rx: watch::Receiver<Snapshot>,
}

impl Runtime {
    /// Creates the runtime and initializes supervisor resources.
    ///
    /// # Errors
    ///
    /// Returns an error when cgroup setup fails, service definitions cannot
    /// be loaded, or runtime resources cannot be created.
    pub fn new() -> Result<Self> {
        cgroup::setup().context("Failed to set up cgroups")?;

        let env = std::env::vars_os()
            .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
            .collect();

        let loaded = loader::load(&env).context("Failed to load service definitions")?;

        let (writer, reader, actor) = logger::create();
        tokio::spawn(actor.run());
        logger::sources::kmsg(&writer);

        let (status, status_rx) = status::channel();
        let driver = Driver::new(loaded, writer, status)?;

        Ok(Self {
            driver,
            reader,
            status_rx,
        })
    }

    /// Returns a log reader suitable for the transport layer.
    #[must_use = "the log reader is needed by the transport layer"]
    pub fn logs(&self) -> LogReader {
        self.reader.clone()
    }

    /// Returns a watch receiver of the current service status snapshot.
    #[must_use = "the status receiver carries the live snapshot"]
    pub fn status(&self) -> watch::Receiver<Snapshot> {
        self.status_rx.clone()
    }

    /// Runs the supervisor event loop until the process terminates.
    ///
    /// # Errors
    ///
    /// Returns an error when signal handlers cannot be registered.
    pub async fn run(mut self) -> Result<()> {
        self.driver.run().await
    }
}

/// Provides log querying and live subscription capabilities.
#[derive(Clone)]
pub struct LogReader {
    tx: mpsc::UnboundedSender<LogCommand>,
}

impl Source for LogReader {
    async fn query(&self, service: Option<String>, tail: usize) -> Vec<Entry> {
        let (reply_tx, reply_rx) = oneshot::channel();
        drop(self.tx.send(LogCommand::Query {
            service,
            tail,
            reply: reply_tx,
        }));

        reply_rx.await.unwrap_or_default()
    }

    async fn subscribe(&self) -> Option<broadcast::Receiver<Entry>> {
        let (reply_tx, reply_rx) = oneshot::channel();
        drop(self.tx.send(LogCommand::Subscribe { reply: reply_tx }));

        reply_rx.await.ok()
    }
}

/// Binds and listens on a manager-owned UNIX stream socket at `path`.
///
/// # Errors
///
/// Returns an error when parent directories cannot be created, an existing
/// path at `path` is not a stale UNIX socket, or the socket cannot be bound,
/// listened on, or registered with the tokio runtime.
pub fn bind_listener(path: &Path) -> Result<tokio::net::UnixListener> {
    socket::bind::manager_listener(path)
}
