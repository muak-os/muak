//! Per-kind watch loop with initial replay, relist resync, and backoff reconnect.

use std::path::PathBuf;

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::response::ListSnapshot;
use reconcile_client_unix::events::WatchStream;
use reconcile_client_unix::transport::ApiClient;
use reconcile_queue::backoff;
use tokio::sync::mpsc::UnboundedSender;

use super::stream::{self, End};
use super::{Config, Event, connected};
use crate::cache::Cache;
use crate::clock::Timer;

enum Initial {
    Opened(WatchStream),
    Retry,
    Relist,
}

struct Watch<T: Timer> {
    socket: PathBuf,
    kind: ResolvedKind,
    config: Config,
    timer: T,
    sender: UnboundedSender<Event>,
    client: Option<ApiClient>,
    cache: Cache,
}

impl<T: Timer> Watch<T> {
    async fn run(mut self) {
        let Some(mut failures) = self.initial_phase().await else {
            return;
        };

        loop {
            self.sleep_backoff(failures).await;
            failures = failures.saturating_add(1);
            match self.reconnect_once().await {
                End::Stopped => return,
                End::Ended { progressed } => failures = reset_failures(failures, progressed),
            }
            self.client = None;
        }
    }

    async fn initial_phase(&mut self) -> Option<u32> {
        let mut failures = 0;

        let end = loop {
            match self.initial_open().await {
                Initial::Opened(events) => break self.consume(events).await,
                Initial::Relist => break End::Ended { progressed: false },
                Initial::Retry => self.sleep_backoff(failures).await,
            }
            failures = failures.saturating_add(1);
        };
        self.client = None;

        match end {
            End::Stopped => None,
            End::Ended { progressed } => Some(reset_failures(failures, progressed)),
        }
    }

    async fn initial_open(&mut self) -> Initial {
        let Some(api) = connected(&mut self.client, &self.socket).await.ok() else {
            return Initial::Retry;
        };

        match api.watch_events(&self.kind, 0).await {
            Ok(events) => Initial::Opened(events),
            Err(_) => Initial::Relist,
        }
    }

    async fn reconnect_once(&mut self) -> End {
        let Some(snapshot) = self.relist().await else {
            return End::Ended { progressed: false };
        };
        if !self.emit_snapshot(snapshot) {
            return End::Stopped;
        }
        let from = self.cache.resource_version().unwrap_or(0);
        let Some(events) = self.open(from).await else {
            return End::Ended { progressed: false };
        };

        self.consume(events).await
    }

    async fn consume(&mut self, events: WatchStream) -> End {
        stream::consume(events, &mut self.cache, &self.sender).await
    }

    async fn relist(&mut self) -> Option<ListSnapshot> {
        let api = connected(&mut self.client, &self.socket).await.ok()?;

        api.list_all(&self.kind).await.ok()
    }

    async fn open(&mut self, from: u64) -> Option<WatchStream> {
        let api = connected(&mut self.client, &self.socket).await.ok()?;

        api.watch_events(&self.kind, from).await.ok()
    }

    fn emit_snapshot(&mut self, snapshot: ListSnapshot) -> bool {
        let version = snapshot.resource_version;
        let events = self.cache.reconcile(snapshot.items, version);
        if !events
            .into_iter()
            .all(|event| self.sender.send(event).is_ok())
        {
            return false;
        }

        self.sender
            .send(Event::Bookmark {
                resource_version: version,
            })
            .is_ok()
    }

    async fn sleep_backoff(&mut self, failures: u32) {
        let delay = backoff::delay_ms(
            self.config.base_delay_ms,
            self.config.max_delay_ms,
            failures,
        );

        self.timer.sleep_ms(delay).await;
    }
}

pub(super) async fn run<T: Timer>(
    socket: PathBuf,
    kind: ResolvedKind,
    config: Config,
    timer: T,
    sender: UnboundedSender<Event>,
) {
    Watch {
        socket,
        kind,
        config,
        timer,
        sender,
        client: None,
        cache: Cache::new(),
    }
    .run()
    .await;
}

const fn reset_failures(failures: u32, progressed: bool) -> u32 {
    if progressed { 0 } else { failures }
}
