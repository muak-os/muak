//! Watch events and the stream the store hands to controllers.

use std::sync::mpsc::{Receiver, TryRecvError};

use reconcile_core::meta::ResourceVersion;

use crate::views::ResourceView;

/// Change observed by a watcher.
#[derive(Clone, Debug)]
pub enum WatchEvent {
    /// A resource was added.
    Added(ResourceView),
    /// A resource was modified.
    Modified {
        /// View before the change.
        old: ResourceView,
        /// View after the change.
        new: ResourceView,
    },
    /// A resource was deleted.
    Deleted(ResourceView),
    /// Version marker without a payload.
    Bookmark(ResourceVersion),
    /// The watcher must reread the current state.
    Resync,
}

/// Stream of [`WatchEvent`] values handed out by [`Store::watch`](crate::store::Store::watch).
#[derive(Debug)]
pub struct WatchStream {
    receiver: Receiver<WatchEvent>,
}

impl WatchStream {
    /// Wraps a channel receiver.
    #[must_use = "the stream must be read"]
    pub const fn new(receiver: Receiver<WatchEvent>) -> Self {
        Self { receiver }
    }

    /// Receives the next event, blocking until one is available.
    ///
    /// Returns [`None`] once the sender is gone and no buffered event remains.
    #[must_use = "callers need the next event"]
    pub fn recv(&self) -> Option<WatchEvent> {
        self.receiver.recv().ok()
    }

    /// Receives the next event without blocking.
    ///
    /// # Errors
    ///
    /// Returns [`TryRecvError::Empty`] when no event is ready yet and
    /// [`TryRecvError::Disconnected`] once the sender is gone and no buffered
    /// event remains.
    pub fn try_recv(&self) -> Result<WatchEvent, TryRecvError> {
        self.receiver.try_recv()
    }
}
