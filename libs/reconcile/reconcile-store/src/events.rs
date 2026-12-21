//! Watch events, bounded watcher queues, and pollable watch feeds.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use std::sync::Mutex;

use reconcile_core::meta::ResourceVersion;

use crate::types::ResourceSnapshot;

/// Maximum number of events retained per kind for watch replay.
pub const HISTORY_CAPACITY: usize = 1024;

/// Maximum number of pending live events buffered per watcher before resync.
pub const WATCH_QUEUE_CAPACITY: usize = 64;

/// Event delivered to a watch feed in resource version order.
#[derive(Clone, Debug, PartialEq)]
pub enum WatchEvent {
    /// A resource was created.
    Added(ResourceSnapshot),
    /// A resource was modified.
    Modified(ResourceSnapshot),
    /// A resource was removed.
    Deleted(ResourceSnapshot),
    /// Store-wide position bookmark.
    Bookmark(ResourceVersion),
    /// Terminal event requesting a client relist after queue overflow.
    Resync,
}

impl WatchEvent {
    /// Returns the event store version when the event carries one.
    #[must_use = "callers need the event version"]
    pub const fn resource_version(&self) -> Option<ResourceVersion> {
        match *self {
            Self::Added(ref snapshot)
            | Self::Modified(ref snapshot)
            | Self::Deleted(ref snapshot) => Some(snapshot.resource.meta.resource_version),
            Self::Bookmark(version) => Some(version),
            Self::Resync => None,
        }
    }
}

/// Pollable watch subscription owning replay events and a live watcher queue.
pub struct WatchFeed {
    pending: VecDeque<WatchEvent>,
    queue: Arc<Mutex<WatcherQueue>>,
}

impl WatchFeed {
    /// Builds a feed from replay events and a shared live queue.
    pub(crate) const fn new(
        pending: VecDeque<WatchEvent>,
        queue: Arc<Mutex<WatcherQueue>>,
    ) -> Self {
        Self { pending, queue }
    }

    /// Returns the next pending event without blocking, or `None` when idle or ended.
    pub fn poll_event(&mut self) -> Option<WatchEvent> {
        if let Some(event) = self.pending.pop_front() {
            return Some(event);
        }

        let mut queue = self.queue.lock().ok()?;

        queue.events.pop_front()
    }

    /// Returns whether no replay events remain and the live queue has ended.
    #[must_use = "callers need to distinguish idle from ended feeds"]
    pub fn is_ended(&self) -> bool {
        if !self.pending.is_empty() {
            return false;
        }

        self.queue
            .lock()
            .map_or(true, |queue| queue.events.is_empty() && !queue.accepting)
    }
}

impl Drop for WatchFeed {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.dropped = true;
            queue.accepting = false;
            queue.events.clear();
        }
    }
}

/// Bounded per-watcher queue shared between the store and the watch feed.
pub(crate) struct WatcherQueue {
    events: VecDeque<WatchEvent>,
    accepting: bool,
    dropped: bool,
}

impl WatcherQueue {
    /// Creates an empty live watcher queue.
    pub(crate) const fn new() -> Self {
        Self {
            events: VecDeque::new(),
            accepting: true,
            dropped: false,
        }
    }

    /// Appends a live event or collapses the queue to a terminal resync.
    pub(crate) fn push(&mut self, event: WatchEvent) {
        if !self.accepting {
            return;
        }
        if self.events.len() >= WATCH_QUEUE_CAPACITY {
            self.events.clear();
            self.events.push_back(WatchEvent::Resync);
            self.accepting = false;

            return;
        }
        self.events.push_back(event);
    }

    /// Returns whether the feed was dropped.
    pub(crate) const fn is_dropped(&self) -> bool {
        self.dropped
    }
}
