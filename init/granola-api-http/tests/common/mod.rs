//! Shared test fixtures for granola HTTP/2 server integration tests.

#![cfg(test)]

extern crate alloc;

use alloc::sync::Arc;
use core::future::Future;
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use api_http::client::Client;
use granola_api::Health;
use granola_api::log::{Level, Stream};
use granola_api::service::Status;
use granola_api_io::{Entry, Snapshot, Source, State};
use tempfile::TempDir;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

/// Broadcast sender controller shared with [`FakeSource`].
#[derive(Clone)]
pub(crate) struct Live {
    sender: Arc<Mutex<Option<broadcast::Sender<Entry>>>>,
}

impl Live {
    /// Sends an entry to the active broadcast channel.
    pub(crate) fn send(&self, entry: Entry) {
        if let Ok(guard) = self.sender.lock()
            && let Some(sender) = guard.as_ref()
        {
            drop(sender.send(entry));
        }
    }

    /// Drops the broadcast sender so subscribers observe channel closure.
    pub(crate) fn close(&self) {
        if let Ok(mut guard) = self.sender.lock() {
            drop(guard.take());
        }
    }
}

/// Configurable in-memory log source used by HTTP integration tests.
pub(crate) struct FakeSource {
    entries: Vec<Entry>,
    live: Option<Live>,
}

impl FakeSource {
    /// Creates a source with stored entries and no live subscription.
    pub(crate) fn new(entries: Vec<Entry>) -> Self {
        Self {
            entries,
            live: None,
        }
    }

    /// Creates a source with stored entries and a live broadcast channel.
    pub(crate) fn live(entries: Vec<Entry>, capacity: usize) -> (Self, Live) {
        let (sender, _receiver) = broadcast::channel(capacity);
        let live = Live {
            sender: Arc::new(Mutex::new(Some(sender))),
        };

        (
            Self {
                entries,
                live: Some(live.clone()),
            },
            live,
        )
    }
}

impl Source for FakeSource {
    fn query(
        &self,
        service: Option<String>,
        tail: usize,
    ) -> impl Future<Output = Vec<Entry>> + Send {
        let matching: Vec<Entry> = self
            .entries
            .iter()
            .filter(|entry| match service.as_deref() {
                Some(name) if !name.is_empty() => entry.service == name,
                _ => true,
            })
            .cloned()
            .collect();
        let selected = if tail == 0 {
            matching
        } else {
            let skip = matching.len().saturating_sub(tail);

            matching.into_iter().skip(skip).collect()
        };

        core::future::ready(selected)
    }

    fn subscribe(&self) -> impl Future<Output = Option<broadcast::Receiver<Entry>>> + Send {
        let receiver = self.live.as_ref().and_then(|live| {
            let guard = live.sender.lock().ok()?;

            guard.as_ref().map(broadcast::Sender::subscribe)
        });

        core::future::ready(receiver)
    }
}

/// Running granola HTTP/2 server on a temporary Unix socket.
pub(crate) struct TestServer {
    path: PathBuf,
    _dir: TempDir,
    task: JoinHandle<()>,
}

impl TestServer {
    /// Starts a server with the given log source and service status snapshot.
    pub(crate) fn start(reader: FakeSource, snapshot: Snapshot) -> Self {
        let (_status_tx, status_rx) = watch::channel(snapshot);

        Self::start_watch(reader, status_rx)
    }

    /// Starts a server with the given log source and status receiver.
    pub(crate) fn start_watch(reader: FakeSource, status_rx: watch::Receiver<Snapshot>) -> Self {
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("granola.sock");
        let listener = tokio::net::UnixListener::bind(&path).expect("bind test socket");
        let task = tokio::spawn(async move {
            let _result = granola_api_http::serve(listener, reader, status_rx).await;
        });

        Self {
            path,
            _dir: dir,
            task,
        }
    }

    /// Connects a client to the running test server.
    pub(crate) async fn client(&self) -> Client {
        connect_retry(&self.path)
            .await
            .unwrap_or_else(|| panic!("failed to connect to {}", self.path.display()))
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn connect_retry(path: &Path) -> Option<Client> {
    for _ in 0_usize..100 {
        if let Ok(client) = api_http::client::connect_unix(path, Duration::from_millis(500)).await {
            return Some(client);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    None
}

/// Builds an owned entry with the given service, message, timestamp, and defaults.
pub(crate) fn entry(service: &str, message: &str, timestamp: u64) -> Entry {
    Entry {
        timestamp_nanos: timestamp,
        service: service.to_owned(),
        stream: Stream::Stdout,
        level: Level::Info,
        message: message.to_owned(),
    }
}

/// Builds an owned state with explicit optional fields.
pub(crate) fn state(name: &str, status: Status, last_message: Option<&str>) -> State {
    State {
        name: name.to_owned(),
        status,
        restarts: 0,
        pid: Some(10_i32),
        health: Some(Health::Healthy),
        last_message: last_message.map(str::to_owned),
    }
}
