//! Deterministic keyed work queue with bounded active capacity, overflow retention, delays, and backoff.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod backoff;
pub mod limiter;
mod overflow;

use alloc::collections::{BTreeMap, BTreeSet};

/// Result of inserting a key into a [`Queue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertOutcome {
    /// The key was newly queued.
    Inserted,
    /// The key was already queued, pending, or in flight and was left untouched.
    Duplicate,
    /// The key was retained in the overflow set because active capacity is full.
    Pending,
}

/// Error returned by queue operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueError {
    /// The active queue is at capacity.
    Full,
    /// The key is unknown or not in the state required by the operation.
    Invalid,
    /// The key reached the configured maximum number of attempts.
    Exhausted,
}

/// Keyed work queue with bounded active capacity, overflow retention, delays, and backoff.
pub struct Queue<K> {
    capacity: usize,
    base_delay_ms: u64,
    max_delay_ms: u64,
    max_attempts: Option<u32>,
    next_seq: u64,
    records: BTreeMap<K, Record>,
    pending: BTreeSet<K>,
    ready: BTreeSet<(u64, K)>,
    delayed: BTreeSet<(u64, u64, K)>,
}

enum State {
    Ready,
    Delayed,
    InFlight,
}

struct Record {
    attempts: u32,
    state: State,
}

impl<K: Ord + Clone> Queue<K> {
    /// Creates an empty queue with the given capacity and backoff bounds.
    #[must_use = "creates a queue value"]
    pub const fn new(capacity: usize, base_delay_ms: u64, max_delay_ms: u64) -> Self {
        Self {
            capacity,
            base_delay_ms,
            max_delay_ms,
            max_attempts: None,
            next_seq: 0,
            records: BTreeMap::new(),
            pending: BTreeSet::new(),
            ready: BTreeSet::new(),
            delayed: BTreeSet::new(),
        }
    }

    /// Sets the maximum number of requeues allowed per key.
    #[must_use = "configures the queue"]
    pub const fn with_max_attempts(mut self, max_attempts: u32) -> Self {
        self.max_attempts = Some(max_attempts);

        self
    }

    /// Inserts a key that is ready at `now_ms`.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Full`] when the queue is at capacity.
    pub fn insert(&mut self, key: K, now_ms: u64) -> Result<InsertOutcome, QueueError> {
        self.insert_after(key, now_ms, 0)
    }

    /// Inserts a key delayed by `delay_ms` from `now_ms`.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Full`] when the queue is at capacity.
    pub fn insert_after(
        &mut self,
        key: K,
        now_ms: u64,
        delay_ms: u64,
    ) -> Result<InsertOutcome, QueueError> {
        if self.contains(&key) {
            return Ok(InsertOutcome::Duplicate);
        }
        if self.is_full() {
            return Err(QueueError::Full);
        }
        overflow::insert_record(self, key, now_ms, delay_ms);

        Ok(InsertOutcome::Inserted)
    }

    /// Inserts a key or retains it in the overflow set when active capacity is full.
    pub fn enqueue(&mut self, key: K, now_ms: u64) -> InsertOutcome {
        overflow::enqueue(self, key, now_ms)
    }

    /// Reschedules an in-flight key with a zero attempt counter and explicit delay.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Invalid`] for unknown or non in-flight keys.
    pub fn reschedule(&mut self, key: &K, now_ms: u64, delay_ms: u64) -> Result<(), QueueError> {
        overflow::reschedule(self, key, now_ms, delay_ms)
    }

    /// Pops the oldest ready key due at or before `now_ms`, marking it in flight.
    pub fn pop_ready(&mut self, now_ms: u64) -> Option<K> {
        while let Some((_, seq, key)) = self.take_due_delayed(now_ms) {
            self.mark_ready(&key);
            self.ready.insert((seq, key));
        }
        let (_, key) = self.ready.pop_first()?;
        self.mark_in_flight(&key);

        Some(key)
    }

    /// Requeues an in-flight key with exponential backoff and increments its attempts.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Invalid`] for unknown or non in-flight keys, and
    /// [`QueueError::Exhausted`] when the attempt limit was reached.
    pub fn requeue(&mut self, key: &K, now_ms: u64) -> Result<(), QueueError> {
        let next_attempts = self.next_attempts(key)?;
        let due_ms = now_ms.saturating_add(self.backoff_ms(next_attempts));
        let seq = self.take_seq();
        let Some(record) = self.records.get_mut(key) else {
            return Err(QueueError::Invalid);
        };
        record.attempts = next_attempts;
        record.state = State::Delayed;
        self.delayed.insert((due_ms, seq, key.clone()));

        Ok(())
    }

    /// Resets a known key's attempt counter without changing its state.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Invalid`] for an unknown key.
    pub fn forget(&mut self, key: &K) -> Result<(), QueueError> {
        let Some(record) = self.records.get_mut(key) else {
            return Err(QueueError::Invalid);
        };
        record.attempts = 0;

        Ok(())
    }

    /// Removes an in-flight key, frees its capacity, and promotes pending overflow keys.
    ///
    /// # Errors
    ///
    /// Returns [`QueueError::Invalid`] for unknown or non in-flight keys.
    pub fn done(&mut self, key: &K) -> Result<(), QueueError> {
        let Some(record) = self.records.get(key) else {
            return Err(QueueError::Invalid);
        };
        if !matches!(record.state, State::InFlight) {
            return Err(QueueError::Invalid);
        }
        self.records.remove(key);
        overflow::promote_pending(self);

        Ok(())
    }

    /// Discards a retained overflow key without touching active queue records.
    pub fn discard_pending(&mut self, key: &K) -> bool {
        overflow::discard_pending(self, key)
    }

    /// Returns the number of active, in-flight, and pending overflow keys.
    #[must_use = "reports the queue length"]
    pub fn len(&self) -> usize {
        overflow::len(self)
    }

    /// Returns the number of keys retained in the overflow set.
    #[must_use = "reports the pending length"]
    pub fn pending_len(&self) -> usize {
        overflow::pending_len(self)
    }

    /// Returns whether no active or pending keys remain.
    #[must_use = "reports whether the queue is empty"]
    pub fn is_empty(&self) -> bool {
        overflow::is_empty(self)
    }

    /// Returns a known key's current attempt count.
    #[must_use = "reports a key attempt count"]
    pub fn attempts(&self, key: &K) -> Option<u32> {
        self.records.get(key).map(|record| record.attempts)
    }

    /// Returns the earliest wake-up timestamp for `pop_ready`, never before `now_ms`.
    #[must_use = "reports the next due timestamp"]
    pub fn next_due_ms(&self, now_ms: u64) -> Option<u64> {
        if !self.ready.is_empty() {
            return Some(now_ms);
        }
        let due_ms = self.delayed.first().map(|&(due_ms, _, _)| due_ms)?;

        Some(due_ms.max(now_ms))
    }

    const fn take_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);

        seq
    }

    fn take_due_delayed(&mut self, now_ms: u64) -> Option<(u64, u64, K)> {
        let due_ms = self.delayed.first().map(|&(due_ms, _, _)| due_ms)?;
        if due_ms > now_ms {
            return None;
        }

        self.delayed.pop_first()
    }

    fn mark_ready(&mut self, key: &K) {
        let Some(record) = self.records.get_mut(key) else {
            return;
        };
        record.state = State::Ready;
    }

    fn mark_in_flight(&mut self, key: &K) {
        let Some(record) = self.records.get_mut(key) else {
            return;
        };
        record.state = State::InFlight;
    }

    fn next_attempts(&self, key: &K) -> Result<u32, QueueError> {
        let Some(record) = self.records.get(key) else {
            return Err(QueueError::Invalid);
        };
        if !matches!(record.state, State::InFlight) {
            return Err(QueueError::Invalid);
        }
        let next = record.attempts.saturating_add(1);
        if self.max_attempts.is_some_and(|max| next > max) {
            return Err(QueueError::Exhausted);
        }

        Ok(next)
    }

    fn backoff_ms(&self, attempts: u32) -> u64 {
        let exponent = attempts.saturating_sub(1);

        backoff::delay_ms(self.base_delay_ms, self.max_delay_ms, exponent)
    }

    fn contains(&self, key: &K) -> bool {
        self.records.contains_key(key) || self.pending.contains(key)
    }

    fn is_full(&self) -> bool {
        self.records.len() >= self.capacity
    }
}
