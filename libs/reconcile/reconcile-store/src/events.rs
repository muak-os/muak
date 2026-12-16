//! Watch events and the stream the store hands to controllers.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::fmt;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use reconcile_core::meta::ResourceVersion;

use crate::in_memory::MAX_HISTORY;
use crate::views::ResourceView;

pub(crate) const QUEUE_CAPACITY: usize = MAX_HISTORY + 2;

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
        /// View after the change.
        new: ResourceView,
    },
    /// A resource was deleted.
    Deleted(ResourceView),
    /// Version marker without a payload.
    Bookmark(ResourceVersion),
    /// Terminal marker: the watcher must relist and reopen, and the stream ends after it.
    Resync,
}

/// Error returned by [`WatchStream::try_recv`] when it cannot hand out an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TryRecvError {
    /// No event is ready yet.
    Empty,
    /// The publisher is gone and nothing buffered remains.
    Disconnected,
}

impl fmt::Display for TryRecvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match *self {
            Self::Empty => "no event is ready yet",
            Self::Disconnected => "the publisher is gone",
        })
    }
}

impl core::error::Error for TryRecvError {}

/// Stream of [`WatchEvent`] values handed out by [`Store::watch`](crate::store::Store::watch).
#[derive(Debug)]
pub struct WatchStream {
    id: u64,
    queue: Arc<Queue>,
}

impl WatchStream {
    /// Creates a watcher pair, with the store side to publish with and the caller side to read from.
    pub(crate) fn open(id: u64, capacity: usize) -> (Publisher, Self) {
        let queue = Arc::new(Queue::new(capacity));
        let publisher = Publisher {
            queue: Arc::clone(&queue),
        };

        (publisher, Self { id, queue })
    }

    /// Creates a stream that has already ended.
    pub(crate) fn closed(id: u64) -> Self {
        let queue = Arc::new(Queue::new(QUEUE_CAPACITY));
        queue.close();

        Self { id, queue }
    }

    /// Returns the watcher id, to be passed to [`Store::unsubscribe`](crate::store::Store::unsubscribe).
    #[must_use = "the id is needed to unsubscribe"]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Receives the next event, blocking until one is available and returning [`None`] once the sender is gone and the queue is drained.
    #[must_use = "callers need the next event"]
    pub fn recv(&self) -> Option<WatchEvent> {
        self.queue.recv()
    }

    /// Receives the next event without blocking.
    ///
    /// # Errors
    ///
    /// Returns [`TryRecvError`] when no event is ready yet or the publisher is gone with nothing buffered.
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
    /// Pushes an event, collapsing the queue to a terminal `Resync` and closing it on overflow, and returning `false` once the queue is closed or abandoned.
    pub(crate) fn send(&self, event: WatchEvent) -> bool {
        self.queue.push(event)
    }

    /// Collapses the queue to a terminal `Resync` and closes it so the reader drains it and then disconnects.
    pub(crate) fn resync(&self) {
        self.queue.resync();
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

#[derive(Debug)]
struct Queue {
    state: Mutex<State>,
    ready: Condvar,
    capacity: usize,
}

impl Queue {
    const fn new(capacity: usize) -> Self {
        Self {
            state: Mutex::new(State {
                events: VecDeque::new(),
                closed: false,
                abandoned: false,
            }),
            ready: Condvar::new(),
            capacity,
        }
    }

    fn push(&self, event: WatchEvent) -> bool {
        let mut state = lock(&self.state);
        if state.closed || state.abandoned {
            return false;
        }
        if state.events.len() >= self.capacity {
            collapse(&mut state);
            self.ready.notify_all();

            return false;
        }
        state.events.push_back(event);
        self.ready.notify_one();

        true
    }

    fn resync(&self) {
        let mut state = lock(&self.state);
        if state.closed || state.abandoned {
            return;
        }
        collapse(&mut state);
        self.ready.notify_all();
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

fn collapse(state: &mut State) {
    state.events.clear();
    state.events.push_back(WatchEvent::Resync);
    state.closed = true;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
