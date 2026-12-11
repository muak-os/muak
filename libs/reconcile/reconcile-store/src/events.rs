//! Watch events and the stream the store hands to controllers.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use std::sync::mpsc::TryRecvError;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use reconcile_core::meta::ResourceVersion;

use crate::in_memory::MAX_HISTORY;
use crate::views::ResourceView;

// Maximum number of events buffered per watcher before the queue collapses to
// a [`WatchEvent::Resync`].
//
// The bound holds a full history replay, its terminating bookmark, and a live
// event that arrives while the replay is still in flight.
const QUEUE_CAPACITY: usize = MAX_HISTORY + 2;

// A full replay must fit without triggering a resync.
const _: () = assert!(
    QUEUE_CAPACITY > MAX_HISTORY,
    "a watcher queue must hold a full history replay"
);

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
///
/// The stream reads from a bounded queue. A consumer that falls behind receives
/// [`WatchEvent::Resync`] and must reread the current state instead of relying
/// on a complete event history. Events are never dropped silently without that
/// marker.
///
/// The owner of a stream must call
/// [`Store::unsubscribe`](crate::store::Store::unsubscribe) with [`WatchStream::id`]
/// once it stops reading. A store may also prune a watcher whose receiver is
/// gone, but such pruning only happens on the next write of that kind.
#[derive(Debug)]
pub struct WatchStream {
    id: u64,
    queue: Arc<Queue>,
}

impl WatchStream {
    /// Creates a watcher pair: the store side to publish with, and the caller
    /// side to read from.
    pub(crate) fn open(id: u64) -> (Publisher, Self) {
        let queue = Arc::new(Queue::new());
        let publisher = Publisher {
            queue: Arc::clone(&queue),
        };

        (publisher, Self { id, queue })
    }

    /// Creates a stream that has already ended.
    pub(crate) fn closed(id: u64) -> Self {
        let queue = Arc::new(Queue::new());
        queue.close();

        Self { id, queue }
    }

    /// Returns the watcher id, to be passed to
    /// [`Store::unsubscribe`](crate::store::Store::unsubscribe).
    #[must_use = "the id is needed to unsubscribe"]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Receives the next event, blocking until one is available.
    ///
    /// Returns [`None`] once the sender is gone and no buffered event remains.
    #[must_use = "callers need the next event"]
    pub fn recv(&self) -> Option<WatchEvent> {
        self.queue.recv()
    }

    /// Receives the next event without blocking.
    ///
    /// # Errors
    ///
    /// Returns [`TryRecvError::Empty`] when no event is ready yet and
    /// [`TryRecvError::Disconnected`] once the sender is gone and no buffered
    /// event remains.
    pub fn try_recv(&self) -> Result<WatchEvent, TryRecvError> {
        self.queue.try_recv()
    }
}

impl Drop for WatchStream {
    fn drop(&mut self) {
        self.queue.abandon();
    }
}

/// Store side of one watcher, used to publish events into its queue.
pub(crate) struct Publisher {
    queue: Arc<Queue>,
}

impl Publisher {
    /// Pushes an event, returning `false` once the receiver is gone.
    pub(crate) fn send(&self, event: WatchEvent) -> bool {
        self.queue.push(event)
    }

    /// Marks the queue closed so the reader drains it and then disconnects.
    pub(crate) fn close(&self) {
        self.queue.close();
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        self.close();
    }
}

// Bounded event queue shared by a publisher and one stream.
#[derive(Debug)]
struct Queue {
    state: Mutex<State>,
    ready: Condvar,
}

impl Queue {
    const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                events: VecDeque::new(),
                closed: false,
                abandoned: false,
            }),
            ready: Condvar::new(),
        }
    }

    fn push(&self, event: WatchEvent) -> bool {
        let mut state = lock(&self.state);
        if state.closed || state.abandoned {
            return false;
        }
        if state.events.len() >= QUEUE_CAPACITY {
            state.events.clear();
            state.events.push_back(WatchEvent::Resync);
        } else {
            state.events.push_back(event);
        }
        self.ready.notify_one();

        true
    }

    fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        self.ready.notify_all();
    }

    fn abandon(&self) {
        let mut state = lock(&self.state);
        state.abandoned = true;
    }

    fn recv(&self) -> Option<WatchEvent> {
        let mut state = lock(&self.state);
        while state.events.is_empty() && !state.closed {
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }

        state.events.pop_front()
    }

    fn try_recv(&self) -> Result<WatchEvent, TryRecvError> {
        let mut state = lock(&self.state);
        if let Some(event) = state.events.pop_front() {
            return Ok(event);
        }
        if state.closed {
            return Err(TryRecvError::Disconnected);
        }

        Err(TryRecvError::Empty)
    }
}

#[derive(Debug)]
struct State {
    events: VecDeque<WatchEvent>,
    closed: bool,
    abandoned: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
