//! Mutable state guarded by the queue's [`RefCell`](core::cell::RefCell).

use alloc::collections::{BinaryHeap, VecDeque};
use core::cmp::Reverse;
use core::hash::Hash;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::errors::QueueError;
use crate::jobs::WorkQueueConfig;
use crate::throttle::RateLimiter;

#[derive(Debug)]
pub(crate) struct Inner<K> {
    config: WorkQueueConfig,
    ready: VecDeque<K>,
    ready_set: HashSet<K>,
    dirty: HashSet<K>,
    processing: HashSet<K>,
    // Entries are validated against `delayed_index` when popped; cancelled
    // delays stay until they become due.
    delayed: BinaryHeap<Reverse<(Instant, K)>>,
    delayed_index: HashMap<K, Instant>,
    retries: HashMap<K, u32>,
    shutdown: bool,
    draining: bool,
    overflows: u64,
}

impl<K: Clone + Eq + Hash + Ord> Inner<K> {
    /// Builds empty queue state with the given bounds.
    pub(crate) fn new(config: WorkQueueConfig) -> Self {
        Self {
            config,
            ready: VecDeque::new(),
            ready_set: HashSet::new(),
            dirty: HashSet::new(),
            processing: HashSet::new(),
            delayed: BinaryHeap::new(),
            delayed_index: HashMap::new(),
            retries: HashMap::new(),
            shutdown: false,
            draining: false,
            overflows: 0,
        }
    }

    /// Marks a key dirty and ready, coalescing with pending work.
    pub(crate) fn add(&mut self, key: K) -> Result<(), QueueError> {
        if self.shutdown {
            return Err(QueueError::Shutdown);
        }

        if self.processing.contains(&key) {
            self.dirty.insert(key.clone());
            self.delayed_index.remove(&key);
            return Ok(());
        }

        if self.dirty.contains(&key) {
            self.delayed_index.remove(&key);
            self.push_ready(key);
            return Ok(());
        }

        if self.dirty.len() >= self.config.max_depth {
            self.overflows = self.overflows.saturating_add(1);
            return Err(QueueError::Overflow);
        }

        self.delayed_index.remove(&key);
        self.dirty.insert(key.clone());
        self.push_ready(key);
        Ok(())
    }

    /// Marks a key dirty and schedules it for an absolute deadline.
    ///
    /// Earlier deadlines win: the earliest pending deadline is kept and an
    /// immediate add supersedes any delay.
    pub(crate) fn add_after(&mut self, key: K, when: Instant) -> Result<(), QueueError> {
        if self.shutdown {
            return Err(QueueError::Shutdown);
        }

        let is_new = !self.dirty.contains(&key) && !self.processing.contains(&key);
        if is_new && self.dirty.len() >= self.config.max_depth {
            self.overflows = self.overflows.saturating_add(1);
            return Err(QueueError::Overflow);
        }

        self.dirty.insert(key.clone());
        let existing = self.delayed_index.get(&key).copied();
        if existing.is_none_or(|deadline| deadline > when) {
            self.delayed_index.insert(key.clone(), when);
            self.delayed.push(Reverse((when, key)));
        }
        Ok(())
    }

    /// Schedules a key behind the limiter and records its retry count.
    pub(crate) fn add_rate_limited<L: RateLimiter<K>>(
        &mut self,
        key: K,
        now: Instant,
        limiter: &mut L,
    ) -> Result<(), QueueError> {
        if self.shutdown {
            return Err(QueueError::Shutdown);
        }

        let is_new = !self.dirty.contains(&key) && !self.processing.contains(&key);
        if is_new && self.dirty.len() >= self.config.max_depth {
            self.overflows = self.overflows.saturating_add(1);
            return Err(QueueError::Overflow);
        }

        let attempt = limiter.num_requeues(&key).saturating_add(1);
        if attempt > self.config.max_retries {
            return Err(QueueError::MaxRetries);
        }

        let delay = limiter.when(&key);
        self.retries.insert(key.clone(), attempt);
        // An overflowing deadline schedules immediately.
        let when = now.checked_add(delay).unwrap_or(now);
        self.add_after(key, when)
    }

    /// Promotes due delays and removes the next ready key for processing.
    pub(crate) fn take(&mut self, now: Instant) -> Option<K> {
        if self.shutdown && !self.draining {
            return None;
        }

        while self.promote_next(now) {}
        let key = self.ready.pop_front()?;
        self.ready_set.remove(&key);
        self.dirty.remove(&key);
        self.processing.insert(key.clone());
        Some(key)
    }

    /// Releases a processed key and re-queues it when it is still dirty.
    pub(crate) fn done(&mut self, key: &K) {
        self.processing.remove(key);

        if self.shutdown && !self.draining {
            self.dirty.remove(key);
            self.delayed_index.remove(key);
            return;
        }

        if self.dirty.contains(key) && !self.delayed_index.contains_key(key) {
            self.push_ready(key.clone());
        }
    }

    /// Clears the retry count of a key.
    pub(crate) fn forget(&mut self, key: &K) {
        self.retries.remove(key);
    }

    /// Returns how many times a key has been requeued.
    pub(crate) fn num_retries(&self, key: &K) -> u32 {
        self.retries.get(key).copied().unwrap_or_default()
    }

    /// Returns the number of dirty keys.
    pub(crate) fn len(&self) -> usize {
        self.dirty.len()
    }

    /// Returns whether no key is dirty.
    pub(crate) fn is_empty(&self) -> bool {
        self.dirty.is_empty()
    }

    /// Returns the number of keys being processed.
    pub(crate) fn processing_len(&self) -> usize {
        self.processing.len()
    }

    /// Stops the queue, optionally draining pending work.
    pub(crate) fn shutdown(&mut self, drain: bool) {
        self.shutdown = true;
        self.draining = drain;

        if !drain {
            self.ready.clear();
            self.ready_set.clear();
            self.delayed.clear();
            self.delayed_index.clear();
            self.dirty.clear();
        }
    }

    /// Returns whether the queue has been shut down.
    pub(crate) const fn is_shutdown(&self) -> bool {
        self.shutdown
    }

    /// Returns whether the queue is draining after shutdown.
    pub(crate) const fn is_draining(&self) -> bool {
        self.draining
    }

    /// Returns whether no dirty, processing or delayed key remains.
    pub(crate) fn is_drained(&self) -> bool {
        self.dirty.is_empty() && self.processing.is_empty() && self.delayed_index.is_empty()
    }

    /// Returns the next delayed deadline, clamped to the current time.
    pub(crate) fn next_wake(&self, now: Instant) -> Option<Instant> {
        if self.shutdown && !self.draining {
            return None;
        }

        self.delayed.peek().map(|entry| (entry.0.0).max(now))
    }

    /// Returns how many adds were rejected for overflow.
    pub(crate) const fn overflow_count(&self) -> u64 {
        self.overflows
    }

    fn promote_next(&mut self, now: Instant) -> bool {
        let Some((when, key)) = self.next_due(now) else {
            return false;
        };
        self.delayed.pop();

        if self.delayed_index.get(&key) != Some(&when) {
            return true;
        }
        self.delayed_index.remove(&key);

        if self.processing.contains(&key) {
            self.dirty.insert(key);
            return true;
        }

        self.dirty.insert(key.clone());
        self.push_ready(key);
        true
    }

    fn next_due(&self, now: Instant) -> Option<(Instant, K)> {
        let entry = self.delayed.peek()?;
        if entry.0.0 > now {
            return None;
        }
        Some((entry.0.0, entry.0.1.clone()))
    }

    fn push_ready(&mut self, key: K) {
        if self.ready_set.insert(key.clone()) {
            self.ready.push_back(key);
        }
    }
}
