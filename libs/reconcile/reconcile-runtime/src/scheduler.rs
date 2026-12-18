//! Bounded work queue wrapper retaining capacity-overflow keys for later enqueue.

use alloc::collections::BTreeSet;

use reconcile_queue::limiter::TokenBucket;
use reconcile_queue::{Queue, QueueError};

use crate::wire::identity::ResourceKey;

/// Bounded work queue retaining deduplicated overflow keys until capacity frees.
pub(crate) struct WorkQueue {
    queue: Queue<ResourceKey>,
    pending: BTreeSet<ResourceKey>,
}

impl WorkQueue {
    /// Creates a work queue with capacity, backoff bounds, and optional attempt limit.
    pub(crate) const fn new(
        capacity: usize,
        base_delay_ms: u64,
        max_delay_ms: u64,
        max_attempts: Option<u32>,
    ) -> Self {
        let mut queue = Queue::new(capacity, base_delay_ms, max_delay_ms);
        if let Some(max_attempts) = max_attempts {
            queue = queue.with_max_attempts(max_attempts);
        }

        Self {
            queue,
            pending: BTreeSet::new(),
        }
    }

    /// Inserts a key immediately or retains it in the overflow set when full.
    pub(crate) fn enqueue(&mut self, key: ResourceKey, now_ms: u64) {
        if let Err(QueueError::Full) = self.queue.insert(key.clone(), now_ms) {
            let _inserted = self.pending.insert(key);
        }
        self.refill(now_ms);
    }

    /// Pops the oldest ready key and refills any free capacity from overflow keys.
    pub(crate) fn pop_ready(&mut self, now_ms: u64) -> Option<ResourceKey> {
        let key = self.queue.pop_ready(now_ms);
        self.refill(now_ms);

        key
    }

    /// Returns the earliest wake-up timestamp for queued work.
    pub(crate) fn next_due_ms(&self, now_ms: u64) -> Option<u64> {
        self.queue.next_due_ms(now_ms)
    }

    /// Completes an in-flight key and re-enqueues overflow keys into freed capacity.
    pub(crate) fn done(&mut self, key: &ResourceKey, now_ms: u64) {
        let _result = self.queue.done(key);
        self.refill(now_ms);
    }

    /// Completes an in-flight key and schedules it again after `delay_ms`.
    pub(crate) fn reschedule(&mut self, key: &ResourceKey, now_ms: u64, delay_ms: u64) {
        let _result = self.queue.done(key);
        let _result = self.queue.insert_after(key.clone(), now_ms, delay_ms);
        self.refill(now_ms);
    }

    /// Requeues an in-flight key with backoff or drops it when retries are exhausted.
    pub(crate) fn requeue_backoff(&mut self, key: &ResourceKey, now_ms: u64) {
        match self.queue.requeue(key, now_ms) {
            Ok(()) => {}
            Err(QueueError::Invalid | QueueError::Exhausted | QueueError::Full) => {
                let _result = self.queue.done(key);
            }
        }
        self.refill(now_ms);
    }

    /// Requeues a conflict immediately while tokens remain, then falls back to backoff.
    pub(crate) fn requeue_conflict(
        &mut self,
        key: &ResourceKey,
        now_ms: u64,
        bucket: &mut TokenBucket,
    ) {
        if bucket.try_acquire(now_ms) {
            self.reschedule(key, now_ms, 0);
        } else {
            self.requeue_backoff(key, now_ms);
        }
    }

    /// Removes a pending overflow key so deleted resources are not re-enqueued.
    pub(crate) fn discard_pending(&mut self, key: &ResourceKey) {
        let _removed = self.pending.remove(key);
    }

    fn refill(&mut self, now_ms: u64) {
        while self.insert_next_pending(now_ms) {}
    }

    fn insert_next_pending(&mut self, now_ms: u64) -> bool {
        let Some(key) = self.pending.first().cloned() else {
            return false;
        };
        if matches!(
            self.queue.insert(key.clone(), now_ms),
            Err(QueueError::Full)
        ) {
            return false;
        }
        let _removed = self.pending.remove(&key);

        true
    }

    /// Returns the total number of active and pending keys.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.queue.len().saturating_add(self.pending.len())
    }

    /// Returns whether no active or pending keys remain.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty() && self.pending.is_empty()
    }

    /// Returns the number of queued overflow keys.
    #[cfg(test)]
    pub(crate) fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Returns a key's current retry attempt count.
    #[cfg(test)]
    pub(crate) fn attempts(&self, key: &ResourceKey) -> Option<u32> {
        self.queue.attempts(key)
    }
}

#[cfg(test)]
mod tests {
    use reconcile_queue::limiter::TokenBucket;

    use super::WorkQueue;
    use crate::wire::identity::ResourceKey;

    fn key(name: &str) -> ResourceKey {
        ResourceKey {
            api_version: "example.test/v1".to_owned(),
            kind: "Widget".to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn overflow_keys_reenqueue_after_done_frees_capacity() {
        // ARRANGE
        let mut queue = WorkQueue::new(1, 10, 100, None);
        queue.enqueue(key("a"), 0);
        queue.enqueue(key("b"), 0);
        queue.enqueue(key("b"), 0);
        let pending_before = queue.pending_len();

        // ACT
        let first = queue.pop_ready(0);
        let while_full = queue.pop_ready(0);
        queue.done(&key("a"), 0);
        let second = queue.pop_ready(0);
        queue.done(&key("b"), 0);

        // ASSERT
        assert_eq!(pending_before, 1);
        assert_eq!(first, Some(key("a")));
        assert_eq!(while_full, None);
        assert_eq!(second, Some(key("b")));
        assert!(queue.is_empty());
        assert_eq!(queue.len(), 0);
    }

    #[test]
    fn reschedule_resets_attempts_and_preserves_overflow_key() {
        // ARRANGE
        let mut queue = WorkQueue::new(1, 10, 100, None);
        let item_key = key("one");
        queue.enqueue(item_key.clone(), 0);
        let _popped = queue.pop_ready(0).unwrap();
        queue.requeue_backoff(&item_key, 0);
        let _popped = queue.pop_ready(10).unwrap();
        queue.enqueue(key("two"), 10);

        // ACT
        queue.reschedule(&item_key, 10, 250);
        let early = queue.pop_ready(259);
        let due = queue.pop_ready(260);

        // ASSERT
        assert_eq!(early, None);
        assert_eq!(due, Some(item_key.clone()));
        assert_eq!(queue.attempts(&item_key), Some(0));
        assert_eq!(queue.pending_len(), 1);
        queue.done(&item_key, 260);
        assert_eq!(queue.pop_ready(260), Some(key("two")));
    }

    #[test]
    fn backoff_requeue_drains_pending_after_exhaustion() {
        // ARRANGE
        let mut queue = WorkQueue::new(1, 10, 100, Some(1));
        let item_key = key("one");
        queue.enqueue(item_key.clone(), 0);
        let _popped = queue.pop_ready(0).unwrap();
        queue.enqueue(key("two"), 0);

        // ACT
        queue.requeue_backoff(&item_key, 0);
        let after_first = queue.attempts(&item_key);
        let _popped = queue.pop_ready(10).unwrap();
        queue.requeue_backoff(&item_key, 10);
        let next = queue.pop_ready(10);

        // ASSERT
        assert_eq!(after_first, Some(1));
        assert_eq!(next, Some(key("two")));
        assert_eq!(queue.pending_len(), 0);
    }

    #[test]
    fn conflict_requeue_uses_bucket_then_backoff() {
        // ARRANGE
        let mut queue = WorkQueue::new(4, 10, 100, None);
        let item_key = key("one");
        queue.enqueue(item_key.clone(), 0);
        let _popped = queue.pop_ready(0).unwrap();
        let mut empty_bucket = TokenBucket::new(1, 0, 100);

        // ACT
        queue.requeue_conflict(&item_key, 100, &mut empty_bucket);
        let backoff_due = queue.next_due_ms(100);
        let _popped = queue.pop_ready(110).unwrap();
        let mut ready_bucket = TokenBucket::new(1, 1, 110);
        queue.requeue_conflict(&item_key, 110, &mut ready_bucket);
        let immediate_due = queue.next_due_ms(110);
        let popped = queue.pop_ready(110);

        // ASSERT
        assert_eq!(backoff_due, Some(110));
        assert_eq!(queue.attempts(&item_key), Some(0));
        assert_eq!(immediate_due, Some(110));
        assert_eq!(popped, Some(item_key));
    }

    #[test]
    fn discard_pending_removes_deleted_keys_without_touching_active_queue() {
        // ARRANGE
        let mut queue = WorkQueue::new(1, 10, 100, None);
        queue.enqueue(key("a"), 0);
        queue.enqueue(key("b"), 0);

        // ACT
        queue.discard_pending(&key("b"));
        let _popped = queue.pop_ready(0).unwrap();
        queue.done(&key("a"), 0);

        // ASSERT
        assert_eq!(queue.pending_len(), 0);
        assert!(queue.is_empty());
    }
}
