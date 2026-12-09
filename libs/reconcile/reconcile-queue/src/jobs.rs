//! Work queue, its limits and the RAII ticket guards.

use core::cell::RefCell;
use core::hash::Hash;
use std::time::Instant;

use crate::errors::QueueError;
use crate::state::Inner;
use crate::throttle::RateLimiter;
use crate::ticket::Ticket;

/// Bounds enforced by a [`WorkQueue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkQueueConfig {
    /// Maximum number of dirty keys the queue may hold.
    ///
    /// In-flight re-adds are exempt from this bound.
    pub max_depth: usize,
    /// Maximum number of retries allowed for a single key.
    pub max_retries: u32,
}

/// Work queue for a single controller.
///
/// The state lives behind a [`RefCell`] so a [`Ticket`] can hold
/// `&WorkQueue` and call `done` from its `Drop` while the caller keeps adding
/// keys. The queue is single threaded and not `Sync`.
#[derive(Debug)]
pub struct WorkQueue<K: Clone + Eq + Hash + Ord> {
    inner: RefCell<Inner<K>>,
}

impl Default for WorkQueueConfig {
    fn default() -> Self {
        Self {
            max_depth: 10_000,
            max_retries: 15,
        }
    }
}

impl<K: Clone + Eq + Hash + Ord> WorkQueue<K> {
    /// Builds an empty queue with the given bounds.
    #[must_use = "the queue must be stored or used"]
    pub fn new(config: WorkQueueConfig) -> Self {
        Self {
            inner: RefCell::new(Inner::new(config)),
        }
    }

    /// Adds a key to the ready set, coalescing with pending work.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Shutdown`] after shutdown and
    /// [`QueueError::Overflow`] when the depth bound is reached.
    pub fn add(&self, key: K) -> Result<(), QueueError> {
        self.inner.borrow_mut().add(key)
    }

    /// Schedules a key to become ready at an absolute deadline.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Shutdown`] after shutdown and
    /// [`QueueError::Overflow`] when the depth bound is reached.
    pub fn add_after(&self, key: K, when: Instant) -> Result<(), QueueError> {
        self.inner.borrow_mut().add_after(key, when)
    }

    /// Schedules a key behind the limiter after recording the attempt.
    ///
    /// The limiter must not call back into this queue.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Shutdown`] after shutdown,
    /// [`QueueError::Overflow`] when the depth bound is reached and
    /// [`QueueError::MaxRetries`] when the retry bound is exceeded.
    pub fn add_rate_limited<L>(
        &self,
        key: K,
        now: Instant,
        limiter: &mut L,
    ) -> Result<(), QueueError>
    where
        L: RateLimiter<K>,
    {
        self.inner.borrow_mut().add_rate_limited(key, now, limiter)
    }

    /// Takes the next ready key and returns a ticket guarding it.
    ///
    /// Dropping the ticket calls `done`, so a forgotten release is impossible.
    #[must_use = "the ticket must be processed or dropped"]
    pub fn get(&self, now: Instant) -> Option<Ticket<'_, K>> {
        let key = self.inner.borrow_mut().take(now)?;
        Some(Ticket::new(self, key))
    }

    /// Clears the retry count of a key.
    ///
    /// Does not reset the `RateLimiter`; call `RateLimiter::forget` as well.
    pub fn forget(&self, key: &K) {
        self.inner.borrow_mut().forget(key);
    }

    /// Returns how many times a key has been requeued.
    #[must_use = "callers need the retry count"]
    pub fn num_retries(&self, key: &K) -> u32 {
        self.inner.borrow().num_retries(key)
    }

    /// Returns the number of dirty keys.
    ///
    /// Does not include keys that are only scheduled in the delay heap; use
    /// `is_drained` and `next_wake` for those.
    #[must_use = "callers need the queue depth"]
    pub fn len(&self) -> usize {
        self.inner.borrow().len()
    }

    /// Returns whether no key is dirty.
    ///
    /// Does not include keys that are only scheduled in the delay heap; use
    /// `is_drained` and `next_wake` for those.
    #[must_use = "callers need the emptiness answer"]
    pub fn is_empty(&self) -> bool {
        self.inner.borrow().is_empty()
    }

    /// Returns the number of keys being processed.
    #[must_use = "callers need the in-flight count"]
    pub fn processing_len(&self) -> usize {
        self.inner.borrow().processing_len()
    }

    /// Stops the queue, optionally draining pending work.
    pub fn shutdown(&self, drain: bool) {
        self.inner.borrow_mut().shutdown(drain);
    }

    /// Returns whether the queue has been shut down.
    #[must_use = "callers need the shutdown state"]
    pub fn is_shutdown(&self) -> bool {
        self.inner.borrow().is_shutdown()
    }

    /// Returns whether the queue is draining after shutdown.
    #[must_use = "callers need the draining state"]
    pub fn is_draining(&self) -> bool {
        self.inner.borrow().is_draining()
    }

    /// Returns whether no dirty, processing or delayed key remains.
    #[must_use = "callers need the drained state"]
    pub fn is_drained(&self) -> bool {
        self.inner.borrow().is_drained()
    }

    /// Returns the next delayed deadline, clamped to the current time.
    ///
    /// May report a cancelled deadline once until it is popped.
    #[must_use = "callers need the wake deadline"]
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        self.inner.borrow().next_wake(now)
    }

    /// Returns how many adds were rejected for overflow.
    #[must_use = "callers need the overflow metric"]
    pub fn overflow_count(&self) -> u64 {
        self.inner.borrow().overflow_count()
    }

    /// Releases a processed key and re-queues it when it is still dirty.
    pub(crate) fn done(&self, key: &K) {
        self.inner.borrow_mut().done(key);
    }
}

impl<K: Clone + Eq + Hash + Ord> Default for WorkQueue<K> {
    fn default() -> Self {
        Self::new(WorkQueueConfig::default())
    }
}
