//! Bounded work queue adapter adding conflict rate limiting over the shared queue.

use reconcile_client::wire::identity::ResourceKey;
use reconcile_queue::Queue;
use reconcile_queue::limiter::TokenBucket;

/// Bounded work queue delegating overflow retention, rescheduling, and conflict limiting.
pub(crate) struct WorkQueue {
    queue: Queue<ResourceKey>,
    conflicts: TokenBucket,
}

impl WorkQueue {
    /// Creates a work queue and conflict bucket from the controller configuration.
    pub(crate) const fn new(config: &crate::Config, now_ms: u64) -> Self {
        let mut queue = Queue::new(
            config.queue_capacity,
            config.base_delay_ms,
            config.max_delay_ms,
        );
        if let Some(max_attempts) = config.max_attempts {
            queue = queue.with_max_attempts(max_attempts);
        }
        let conflicts =
            TokenBucket::new(config.conflict_rate_per_sec, config.conflict_burst, now_ms);

        Self { queue, conflicts }
    }

    /// Inserts a key immediately or retains it as pending overflow when full.
    pub(crate) fn enqueue(&mut self, key: ResourceKey, now_ms: u64) {
        let _outcome = self.queue.enqueue(key, now_ms);
    }

    /// Pops the oldest ready key.
    pub(crate) fn pop_ready(&mut self, now_ms: u64) -> Option<ResourceKey> {
        self.queue.pop_ready(now_ms)
    }

    /// Returns the earliest wake-up timestamp for queued work.
    pub(crate) fn next_due_ms(&self, now_ms: u64) -> Option<u64> {
        self.queue.next_due_ms(now_ms)
    }

    /// Completes an in-flight key and promotes any pending overflow keys.
    pub(crate) fn done(&mut self, key: &ResourceKey) {
        if self.queue.done(key).is_err() {
            let _removed = self.queue.discard_pending(key);
        }
    }

    /// Completes an in-flight key and schedules it again after `delay_ms`.
    pub(crate) fn reschedule(&mut self, key: &ResourceKey, now_ms: u64, delay_ms: u64) {
        if self.queue.reschedule(key, now_ms, delay_ms).is_err() {
            let _outcome = self.queue.enqueue(key.clone(), now_ms);
        }
    }

    /// Requeues an in-flight key with backoff or drops it when retries are exhausted.
    pub(crate) fn requeue_backoff(&mut self, key: &ResourceKey, now_ms: u64) {
        if self.queue.requeue(key, now_ms).is_err() {
            self.done(key);
            let _removed = self.queue.discard_pending(key);
        }
    }

    /// Requeues a conflict immediately while tokens remain, then falls back to backoff.
    pub(crate) fn requeue_conflict(&mut self, key: &ResourceKey, now_ms: u64) {
        if self.conflicts.try_acquire(now_ms) {
            self.reschedule(key, now_ms, 0);
        } else {
            self.requeue_backoff(key, now_ms);
        }
    }

    /// Removes a pending overflow key so deleted resources are not re-enqueued.
    pub(crate) fn discard_pending(&mut self, key: &ResourceKey) {
        let _removed = self.queue.discard_pending(key);
    }

    /// Returns the total number of active and pending keys.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.queue.len()
    }

    /// Returns whether no active or pending keys remain.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Returns the number of queued overflow keys.
    #[cfg(test)]
    pub(crate) fn pending_len(&self) -> usize {
        self.queue.pending_len()
    }

    /// Returns a key's current retry attempt count.
    #[cfg(test)]
    pub(crate) fn attempts(&self, key: &ResourceKey) -> Option<u32> {
        self.queue.attempts(key)
    }
}

#[cfg(test)]
mod tests {
    use reconcile_client::wire::identity::ResourceKey;

    use super::WorkQueue;
    use crate::Config;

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
        let mut queue = WorkQueue::new(
            &Config {
                queue_capacity: 1,
                base_delay_ms: 10,
                max_delay_ms: 100,
                ..Config::default()
            },
            0,
        );
        queue.enqueue(key("a"), 0);
        queue.enqueue(key("b"), 0);
        queue.enqueue(key("b"), 0);
        let pending_before = queue.pending_len();

        // ACT
        let first = queue.pop_ready(0);
        let while_full = queue.pop_ready(0);
        queue.done(&key("a"));
        let second = queue.pop_ready(0);
        queue.done(&key("b"));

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
        let mut queue = WorkQueue::new(
            &Config {
                queue_capacity: 1,
                base_delay_ms: 10,
                max_delay_ms: 100,
                ..Config::default()
            },
            0,
        );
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
        queue.done(&item_key);
        assert_eq!(queue.pop_ready(260), Some(key("two")));
    }

    #[test]
    fn backoff_requeue_drains_pending_after_exhaustion() {
        // ARRANGE
        let mut queue = WorkQueue::new(
            &Config {
                queue_capacity: 1,
                base_delay_ms: 10,
                max_delay_ms: 100,
                max_attempts: Some(1),
                ..Config::default()
            },
            0,
        );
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
        let mut queue = WorkQueue::new(
            &Config {
                queue_capacity: 4,
                base_delay_ms: 10,
                max_delay_ms: 100,
                conflict_rate_per_sec: 1,
                conflict_burst: 1,
                ..Config::default()
            },
            0,
        );
        let item_key = key("one");
        queue.enqueue(item_key.clone(), 0);
        let _popped = queue.pop_ready(0).unwrap();

        // ACT
        queue.requeue_conflict(&item_key, 0);
        let immediate_due = queue.next_due_ms(0);
        let _popped = queue.pop_ready(0).unwrap();
        queue.requeue_conflict(&item_key, 0);
        let backoff_due = queue.next_due_ms(0);
        let backoff_attempts = queue.attempts(&item_key);
        let early = queue.pop_ready(9);
        let _popped = queue.pop_ready(10).unwrap();
        queue.requeue_conflict(&item_key, 1_000);
        let refilled_due = queue.next_due_ms(1_000);
        let refilled_attempts = queue.attempts(&item_key);
        let refilled_pop = queue.pop_ready(1_000);

        // ASSERT
        assert_eq!(immediate_due, Some(0));
        assert_eq!(backoff_attempts, Some(1));
        assert_eq!(backoff_due, Some(10));
        assert_eq!(early, None);
        assert_eq!(refilled_due, Some(1_000));
        assert_eq!(refilled_attempts, Some(0));
        assert_eq!(refilled_pop, Some(item_key));
    }

    #[test]
    fn discard_pending_removes_deleted_keys_without_touching_active_queue() {
        // ARRANGE
        let mut queue = WorkQueue::new(
            &Config {
                queue_capacity: 1,
                base_delay_ms: 10,
                max_delay_ms: 100,
                ..Config::default()
            },
            0,
        );
        queue.enqueue(key("a"), 0);
        queue.enqueue(key("b"), 0);

        // ACT
        queue.discard_pending(&key("b"));
        let _popped = queue.pop_ready(0).unwrap();
        queue.done(&key("a"));

        // ASSERT
        assert_eq!(queue.pending_len(), 0);
        assert!(queue.is_empty());
    }
}
