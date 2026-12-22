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
}
