//! Watch feed polling and event encoding.

use alloc::sync::Arc;

use reconcile_core::meta::ResourceVersion;
use reconcile_store::events::{TryRecvError, WatchEvent};
use reconcile_store::store::Store;

use super::{Api, WatchFeed, WatchPoll};
use crate::errors::ApiError;
use crate::wire;

impl<S: Store> WatchFeed<S> {
    /// Returns the watcher id of the feed.
    #[must_use = "callers need the watcher id"]
    pub const fn id(&self) -> u64 {
        self.stream.id()
    }

    /// Returns the resource version of the last encoded event, or `from` before any event.
    #[must_use = "callers need the last sent version"]
    pub const fn last_version(&self) -> ResourceVersion {
        self.last_version
    }

    /// Polls the next encoded event without blocking; emits `Resync` once then [`WatchPoll::Ended`], and ends the feed when the stored type cannot be encoded.
    pub fn poll(&mut self) -> WatchPoll {
        if self.ended {
            return WatchPoll::Ended;
        }
        if let Some(event) = self.pending.take() {
            return self.encode(&event);
        }
        match self.stream.try_recv() {
            Ok(event) => self.encode(&event),
            Err(TryRecvError::Empty) => WatchPoll::Empty,
            Err(TryRecvError::Disconnected) => {
                self.ended = true;
                WatchPoll::Ended
            }
        }
    }

    fn advance_version(&mut self, event: &WatchEvent) {
        let version = match *event {
            WatchEvent::Added(ref view) | WatchEvent::Deleted(ref view) => {
                Some(view.meta().resource_version)
            }
            WatchEvent::Modified { ref new } => Some(new.meta().resource_version),
            WatchEvent::Bookmark(version) => Some(version),
            WatchEvent::Resync => None,
        };
        if let Some(version) = version {
            self.last_version = version;
        }
    }

    fn encode(&mut self, event: &WatchEvent) -> WatchPoll {
        if matches!(*event, WatchEvent::Resync) {
            self.ended = true;
        }
        let Ok(value) = wire::watch_event_json(self.definition, self.codec, event) else {
            self.ended = true;
            return WatchPoll::Ended;
        };
        self.advance_version(event);

        WatchPoll::Event(value)
    }
}

impl<S: Store> Drop for WatchFeed<S> {
    fn drop(&mut self) {
        self.store.unsubscribe(self.id());
    }
}

pub(crate) fn watch<S: Store + Send>(
    api: &Api<S>,
    api_version: &str,
    plural: &str,
    from: ResourceVersion,
) -> Result<WatchFeed<S>, ApiError> {
    let (definition, codec) = api.resolve(api_version, plural)?;
    let stream = api.store.watch(definition.kind(), from);
    let pending = match stream.try_recv() {
        Ok(WatchEvent::Resync) => return Err(ApiError::Gone),
        Ok(event) => Some(event),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => return Err(ApiError::Internal),
    };

    Ok(WatchFeed {
        stream,
        definition,
        codec,
        store: Arc::clone(&api.store),
        pending,
        last_version: from,
        ended: false,
    })
}
