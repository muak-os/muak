//! Shared fixtures and harnesses for the reconcile crates.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context as _, Result, anyhow};
use reconcile_api::api::StoreService;
use reconcile_api::remote::Client;
use reconcile_api::server::{ServeError, serve};
use reconcile_api::specs::{SpecJson, StatusJson};
use reconcile_api::transport::Api;
use reconcile_core::meta::Timestamp;
use reconcile_core::registry::Registry;
use reconcile_store::in_memory::MemoryStore;
use tempfile::TempDir;
use tokio::task::JoinHandle;
use tokio::time::sleep;

const READY_ATTEMPTS: u32 = 100;
const READY_DELAY: Duration = Duration::from_millis(10);

/// Test server serving the resource API on a temporary Unix socket.
pub struct Server {
    _dir: TempDir,
    socket: PathBuf,
    task: JoinHandle<Result<(), ServeError>>,
}

impl Server {
    /// Starts the API on a temporary socket and waits until it accepts.
    ///
    /// # Errors
    ///
    /// Returns an error when the temporary directory cannot be created, the
    /// serve task fails to bind, or the socket does not become ready.
    pub async fn start(
        registry: Registry,
        specs: &'static [&'static dyn SpecJson],
        statuses: &'static [&'static dyn StatusJson],
        finalizers: &'static [&'static str],
    ) -> Result<Self> {
        let dir = TempDir::new().context("cannot create the server directory")?;
        let socket = dir.path().join("reconciled.sock");
        let api = Arc::new(Api::new(
            StoreService::new(MemoryStore::new(registry)),
            registry,
            specs,
            statuses,
            finalizers,
            Box::new(Timestamp::new(0)),
            Mutex::new(Vec::new()),
        ));
        let bound = socket.clone();
        let mut task = tokio::spawn(async move { serve(&bound, api).await });

        if let Err(error) = ready(&socket, &mut task).await {
            task.abort();
            return Err(error);
        }

        Ok(Self {
            _dir: dir,
            socket,
            task,
        })
    }

    /// Connects a client to the running server.
    ///
    /// # Errors
    ///
    /// Returns an error when the socket cannot be reached.
    pub async fn client(&self) -> Result<Client> {
        Client::connect(&self.socket)
            .await
            .context("cannot connect to the test server")
    }

    /// Returns the socket the server listens on.
    #[must_use = "callers need the socket to build their own requests"]
    pub fn socket(&self) -> &Path {
        &self.socket
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn ready(socket: &Path, task: &mut JoinHandle<Result<(), ServeError>>) -> Result<()> {
    for _ in 0..READY_ATTEMPTS {
        if task.is_finished() {
            break;
        }
        if Client::connect(socket).await.is_ok() {
            return Ok(());
        }
        sleep(READY_DELAY).await;
    }

    match task.await {
        Ok(Ok(())) => Err(anyhow!("test server stopped before becoming ready")),
        Ok(Err(error)) => Err(anyhow::Error::new(error).context("test server failed to start")),
        Err(error) => Err(anyhow::Error::new(error).context("test server task failed")),
    }
}
