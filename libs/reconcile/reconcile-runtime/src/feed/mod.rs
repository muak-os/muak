//! Generic multi-kind resource watcher with replay, resync, and reconnect.

mod kind;
mod stream;

use std::path::Path;

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::identity::ResourceKey;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::error::ClientError as RuntimeError;
use reconcile_client_unix::transport::ApiClient;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::clock::Timer;

/// Watcher reconnect backoff configuration in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// First reconnect delay for a failure streak.
    pub base_delay_ms: u64,
    /// Maximum reconnect delay for a failure streak.
    pub max_delay_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_delay_ms: 100,
            max_delay_ms: 5000,
        }
    }
}

/// Resource change or bookmark event emitted by the watcher feed and snapshot reconciliation.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A resource was added to the watched stream or snapshot.
    Added {
        /// Resource identity.
        key: ResourceKey,
        /// Added resource.
        resource: Resource,
    },
    /// A watched resource changed.
    Modified {
        /// Resource identity.
        key: ResourceKey,
        /// Modified resource.
        resource: Resource,
    },
    /// A watched resource was deleted.
    Deleted {
        /// Resource identity.
        key: ResourceKey,
        /// Last known resource object.
        resource: Resource,
    },
    /// A bookmark or list snapshot updated the known resource version.
    Bookmark {
        /// Known resource version after the bookmark or snapshot.
        resource_version: u64,
    },
}

/// Running multi-kind watcher handle with clean task abort on drop.
pub struct Watcher {
    receiver: mpsc::UnboundedReceiver<Event>,
    tasks: Vec<JoinHandle<()>>,
}

impl Watcher {
    /// Waits for the next watcher event.
    pub async fn next_event(&mut self) -> Option<Event> {
        self.receiver.recv().await
    }

    /// Returns the next already buffered event.
    #[must_use = "the buffered event must be inspected"]
    pub fn try_next_event(&mut self) -> Option<Event> {
        self.receiver.try_recv().ok()
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Spawns one watcher task per kind and returns the merged watcher handle.
#[must_use = "the watcher stops immediately when the handle is dropped"]
pub fn spawn<T: Timer>(
    socket: &Path,
    kinds: Vec<ResolvedKind>,
    config: &Config,
    timer: &T,
) -> Watcher {
    let (sender, receiver) = mpsc::unbounded_channel();
    let mut tasks = Vec::with_capacity(kinds.len());
    for kind in kinds {
        tasks.push(tokio::spawn(kind::run(
            socket.to_path_buf(),
            kind,
            config.clone(),
            timer.clone(),
            sender.clone(),
        )));
    }
    drop(sender);

    Watcher { receiver, tasks }
}

/// Returns the shared API client from a connection slot, connecting on first use.
pub(crate) async fn connected<'a>(
    slot: &'a mut Option<ApiClient>,
    socket: &Path,
) -> Result<&'a mut ApiClient, RuntimeError> {
    if slot.is_none() {
        let client = ApiClient::connect(socket).await?;
        *slot = Some(client);
    }

    slot.as_mut()
        .ok_or_else(|| RuntimeError::Other(String::from("client connection unavailable")))
}
