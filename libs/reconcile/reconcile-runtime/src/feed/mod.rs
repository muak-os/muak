//! Generic multi-kind resource watcher with replay, resync, and reconnect.

mod kind;
mod parse;
mod stream;

use std::path::Path;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::clock::Timer;
use crate::discovery::ResolvedKind;
use crate::wire::identity::ResourceKey;
use crate::wire::object::Resource;
use crate::wire::store::{Cache, CacheChange};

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

/// Event emitted by the watcher after updating its local cache.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A resource was added to the cache.
    Added {
        /// Resource identity.
        key: ResourceKey,
        /// Added resource.
        resource: Resource,
    },
    /// A cached resource changed.
    Modified {
        /// Resource identity.
        key: ResourceKey,
        /// Modified resource.
        resource: Resource,
    },
    /// A cached resource was removed.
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

/// Running multi-kind watcher handle with local cache and clean task abort on drop.
pub struct Watcher {
    receiver: mpsc::UnboundedReceiver<Event>,
    tasks: Vec<JoinHandle<()>>,
    cache: Cache,
}

impl Watcher {
    /// Waits for the next watcher event and applies it to the local cache.
    pub async fn next_event(&mut self) -> Option<Event> {
        let event = self.receiver.recv().await?;
        self.apply(&event);

        Some(event)
    }

    /// Returns the next already buffered event and applies it to the local cache.
    #[must_use = "the buffered event must be inspected"]
    pub fn try_next_event(&mut self) -> Option<Event> {
        let Ok(event) = self.receiver.try_recv() else {
            return None;
        };
        self.apply(&event);

        Some(event)
    }

    /// Returns the local cache maintained from delivered events.
    #[must_use = "returns the watcher cache"]
    pub const fn cache(&self) -> &Cache {
        &self.cache
    }

    fn apply(&mut self, event: &Event) {
        match *event {
            Event::Added {
                ref key,
                ref resource,
            }
            | Event::Modified {
                ref key,
                ref resource,
            } => {
                self.cache.insert(key.clone(), resource.clone());
            }
            Event::Deleted { ref key, .. } => {
                self.cache.remove(key);
            }
            Event::Bookmark { resource_version } => {
                self.cache.set_resource_version(resource_version);
            }
        }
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

    Watcher {
        receiver,
        tasks,
        cache: Cache::new(),
    }
}

fn event_from_change(change: CacheChange) -> Event {
    match change {
        CacheChange::Added { key, resource } => Event::Added { key, resource },
        CacheChange::Modified { key, resource } => Event::Modified { key, resource },
        CacheChange::Deleted { key, resource } => Event::Deleted { key, resource },
    }
}
