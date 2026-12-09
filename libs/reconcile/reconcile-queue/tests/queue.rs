//! Behavior tests for the work queue, backoff and rate limiter.

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::Instant;

    use reconcile_queue::backoff::{Backoff as _, Exponential};
    use reconcile_queue::errors::QueueError;
    use reconcile_queue::jobs::{WorkQueue, WorkQueueConfig};
    use reconcile_queue::throttle::{ExponentialRateLimiter, RateLimiter as _};

    const fn assert_send<T: Send>() {}

    #[test]
    fn add_get_done_round_trip() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();

        // ACT
        queue.add(7_u32).unwrap();
        let ticket = queue.get(t0).unwrap();
        let key = *ticket.key();

        // ASSERT
        assert_eq!(key, 7_u32);
        assert_eq!(queue.processing_len(), 1);
        assert_eq!(queue.len(), 0);
        drop(ticket);
        assert_eq!(queue.processing_len(), 0);
        assert!(queue.get(t0).is_none());
    }

    #[test]
    fn add_while_processing_repushes_once() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();
        let ticket = queue.get(t0).unwrap();

        // ACT
        queue.add(1_u32).unwrap();
        queue.add(1_u32).unwrap();
        drop(ticket);

        // ASSERT
        assert_eq!(queue.len(), 1);
        assert!(queue.get(t0).is_some());
        assert!(queue.get(t0).is_none());
    }

    #[test]
    fn add_while_dirty_coalesces() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();

        // ACT
        queue.add(1_u32).unwrap();
        queue.add(1_u32).unwrap();

        // ASSERT
        assert_eq!(queue.len(), 1);
        assert!(queue.get(t0).is_some());
        assert!(queue.get(t0).is_none());
    }

    #[test]
    fn delayed_add_fires_at_deadline() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_millis(10);

        // ACT
        queue.add_after(1_u32, deadline).unwrap();

        // ASSERT
        assert!(queue.get(t0).is_none());
        assert!(queue.get(deadline).is_some());
    }

    #[test]
    fn immediate_add_supersedes_pending_delay() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue
            .add_after(1_u32, t0 + Duration::from_millis(10))
            .unwrap();

        // ACT
        queue.add(1_u32).unwrap();
        let ticket = queue.get(t0);

        // ASSERT
        assert!(ticket.is_some());
        assert!(queue.get(t0 + Duration::from_millis(10)).is_none());
    }

    #[test]
    fn earliest_deadline_wins() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue
            .add_after(1_u32, t0 + Duration::from_millis(20))
            .unwrap();

        // ACT
        queue
            .add_after(1_u32, t0 + Duration::from_millis(10))
            .unwrap();
        let early = queue.get(t0 + Duration::from_millis(10));
        let late = queue.get(t0 + Duration::from_millis(20));

        // ASSERT
        assert!(early.is_some());
        assert!(late.is_none());
    }

    #[test]
    fn delayed_add_while_processing_fires_after_done() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();
        let ticket = queue.get(t0).unwrap();

        // ACT
        queue
            .add_after(1_u32, t0 + Duration::from_millis(10))
            .unwrap();
        drop(ticket);

        // ASSERT
        assert!(queue.get(t0 + Duration::from_millis(10)).is_some());
    }

    #[test]
    fn delayed_add_while_ready_refires_after_processing() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();
        queue
            .add_after(1_u32, t0 + Duration::from_millis(10))
            .unwrap();

        // ACT
        let first = queue.get(t0);
        assert!(first.is_some());
        drop(first);

        // ASSERT
        assert!(queue.get(t0).is_none());
        assert!(queue.get(t0 + Duration::from_millis(10)).is_some());
    }

    #[test]
    fn ticket_drop_calls_done() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();

        // ACT
        let ticket = queue.get(t0).unwrap();
        let before = queue.processing_len();
        drop(ticket);
        let after = queue.processing_len();

        // ASSERT
        assert_eq!(before, 1);
        assert_eq!(after, 0);
    }

    #[test]
    fn shutdown_without_drain_rejects_work() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();

        // ACT
        queue.shutdown(false);

        // ASSERT
        assert!(queue.is_shutdown());
        assert!(!queue.is_draining());
        assert_eq!(queue.add(2_u32), Err(QueueError::Shutdown));
        assert!(queue.get(t0).is_none());
        assert!(queue.is_drained());
    }

    #[test]
    fn shutdown_with_drain_serves_ready_work() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();

        // ACT
        queue.shutdown(true);

        // ASSERT
        assert!(queue.is_draining());
        assert!(queue.get(t0).is_some());
    }

    #[test]
    fn overflow_counts_only_new_keys() {
        // ARRANGE
        let config = WorkQueueConfig {
            max_depth: 1,
            max_retries: 15,
        };
        let queue = WorkQueue::new(config);
        queue.add(1_u32).unwrap();

        // ACT
        let rejected = queue.add(2_u32);
        let coalesced = queue.add(1_u32);

        // ASSERT
        assert_eq!(rejected, Err(QueueError::Overflow));
        assert_eq!(coalesced, Ok(()));
        assert_eq!(queue.overflow_count(), 1);
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn rate_limited_adds_bounded_by_max_retries() {
        // ARRANGE
        let config = WorkQueueConfig {
            max_depth: 10_000,
            max_retries: 2,
        };
        let queue = WorkQueue::new(config);
        let mut limiter = ExponentialRateLimiter::new(Exponential::default());
        let t0 = Instant::now();

        // ACT
        let first = queue.add_rate_limited(1_u32, t0, &mut limiter);
        let second = queue.add_rate_limited(1_u32, t0, &mut limiter);
        let third = queue.add_rate_limited(1_u32, t0, &mut limiter);
        let retries = queue.num_retries(&1_u32);
        queue.forget(&1_u32);
        let reset = queue.num_retries(&1_u32);

        // ASSERT
        assert_eq!(first, Ok(()));
        assert_eq!(second, Ok(()));
        assert_eq!(third, Err(QueueError::MaxRetries));
        assert_eq!(retries, 2);
        assert_eq!(reset, 0);
    }

    #[test]
    fn next_wake_reports_earliest_deadline_and_clamps() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        let early = t0 + Duration::from_millis(10);
        let late = t0 + Duration::from_millis(20);
        queue.add_after(1_u32, early).unwrap();
        queue.add_after(2_u32, late).unwrap();

        // ACT
        let upcoming = queue.next_wake(t0);
        let clamped = queue.next_wake(t0 + Duration::from_millis(15));

        // ASSERT
        assert_eq!(upcoming, Some(early));
        assert_eq!(clamped, Some(t0 + Duration::from_millis(15)));
    }

    #[test]
    fn delayed_entry_keeps_queue_undrained() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();

        // ACT
        queue
            .add_after(1_u32, t0 + Duration::from_millis(10))
            .unwrap();

        // ASSERT
        assert!(!queue.is_drained());
    }

    #[test]
    fn empty_queue_is_drained() {
        // ARRANGE
        let queue = WorkQueue::<u32>::new(WorkQueueConfig::default());

        // ACT
        let drained = queue.is_drained();

        // ASSERT
        assert!(drained);
    }

    #[test]
    fn exponential_backoff_doubles_and_caps() {
        // ARRANGE
        let backoff = Exponential::default();

        // ACT
        let attempt_0 = backoff.next_delay(0);
        let attempt_1 = backoff.next_delay(1);
        let attempt_3 = backoff.next_delay(3);
        let attempt_100 = backoff.next_delay(100);

        // ASSERT
        assert_eq!(attempt_0, Duration::from_millis(5));
        assert_eq!(attempt_1, Duration::from_millis(10));
        assert_eq!(attempt_3, Duration::from_millis(40));
        assert_eq!(attempt_100, Duration::from_secs(1_000));
    }

    #[test]
    fn rate_limiter_counts_and_forgets() {
        // ARRANGE
        let mut limiter = ExponentialRateLimiter::new(Exponential::default());
        let key = 1_u32;

        // ACT
        let first = limiter.when(&key);
        let second = limiter.when(&key);
        let third = limiter.when(&key);
        let requeues = limiter.num_requeues(&key);
        limiter.forget(&key);
        let reset = limiter.num_requeues(&key);

        // ASSERT
        assert_eq!(first, Duration::from_millis(5));
        assert_eq!(second, Duration::from_millis(10));
        assert_eq!(third, Duration::from_millis(20));
        assert_eq!(requeues, 3);
        assert_eq!(reset, 0);
    }

    #[test]
    fn add_cancels_delay_of_tracked_key() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_millis(10);
        queue.add(1_u32).unwrap();
        queue.add_after(1_u32, deadline).unwrap();
        drop(queue.get(t0).unwrap());

        // ACT
        queue.add(1_u32).unwrap();
        drop(queue.get(t0).unwrap());
        let late = queue.get(deadline);

        // ASSERT
        assert!(late.is_none());
        assert!(queue.is_drained());
    }

    #[test]
    fn next_wake_is_none_when_idle_or_stopped() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        let idle = queue.next_wake(t0);
        queue
            .add_after(1_u32, t0 + Duration::from_millis(10))
            .unwrap();

        // ACT
        queue.shutdown(false);
        let stopped = queue.next_wake(t0);

        // ASSERT
        assert!(idle.is_none());
        assert!(stopped.is_none());
    }

    #[test]
    fn shutdown_with_drain_serves_delayed_work() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_millis(10);
        queue.add_after(1_u32, deadline).unwrap();

        // ACT
        queue.shutdown(true);
        let early = queue.get(t0);
        let late = queue.get(deadline);

        // ASSERT
        assert!(early.is_none());
        assert!(late.is_some());
    }

    #[test]
    fn is_drained_waits_for_outstanding_ticket() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();
        let ticket = queue.get(t0).unwrap();

        // ACT
        let busy = queue.is_drained();
        drop(ticket);
        let idle = queue.is_drained();

        // ASSERT
        assert!(!busy);
        assert!(idle);
    }

    #[test]
    fn len_and_empty_ignore_delay_only_keys() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_millis(10);
        queue.add(1_u32).unwrap();
        queue.add_after(1_u32, deadline).unwrap();
        drop(queue.get(t0).unwrap());

        // ACT
        let len = queue.len();
        let empty = queue.is_empty();
        let drained = queue.is_drained();
        let wake = queue.next_wake(t0);

        // ASSERT
        assert_eq!(len, 0);
        assert!(empty);
        assert!(!drained);
        assert_eq!(wake, Some(deadline));
    }

    #[test]
    fn overflow_counts_delayed_and_rate_limited_keys() {
        // ARRANGE
        let config = WorkQueueConfig {
            max_depth: 1,
            max_retries: 15,
        };
        let queue = WorkQueue::new(config);
        let mut limiter = ExponentialRateLimiter::new(Exponential::default());
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();

        // ACT
        let delayed = queue.add_after(2_u32, t0 + Duration::from_millis(10));
        let rate_limited = queue.add_rate_limited(3_u32, t0, &mut limiter);

        // ASSERT
        assert_eq!(delayed, Err(QueueError::Overflow));
        assert_eq!(rate_limited, Err(QueueError::Overflow));
        assert_eq!(queue.overflow_count(), 2);
    }

    #[test]
    fn in_flight_readds_exceed_max_depth() {
        // ARRANGE
        let config = WorkQueueConfig {
            max_depth: 1,
            max_retries: 15,
        };
        let queue = WorkQueue::new(config);
        let t0 = Instant::now();
        queue.add(1_u32).unwrap();
        let first = queue.get(t0).unwrap();
        queue.add(2_u32).unwrap();
        let second = queue.get(t0).unwrap();

        // ACT
        queue.add(1_u32).unwrap();
        queue.add(2_u32).unwrap();
        let len = queue.len();

        // ASSERT
        assert_eq!(len, 2);
        drop(first);
        drop(second);
    }

    #[test]
    fn backoff_caps_at_attempt_32() {
        // ARRANGE
        let backoff = Exponential::default();

        // ACT
        let delay = backoff.next_delay(32);

        // ASSERT
        assert_eq!(delay, Duration::from_secs(1_000));
    }

    #[test]
    fn work_queue_is_send() {
        // ARRANGE
        // Send is a compile time bound with no runtime setup.
        // ACT
        assert_send::<WorkQueue<u32>>();
        // ASSERT
        // Reaching this point means WorkQueue<u32> is Send.
    }
}
