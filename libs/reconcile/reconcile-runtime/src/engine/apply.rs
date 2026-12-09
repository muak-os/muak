//! Applying a reconcile outcome to the queue and rate limiter.

use std::time::Instant;

use reconcile_core::key::Key;
use reconcile_queue::backoff::Exponential;
use reconcile_queue::errors::QueueError;
use reconcile_queue::jobs::WorkQueue;
use reconcile_queue::throttle::{ExponentialRateLimiter, RateLimiter as _};

use super::errors::DriverError;
use crate::outcome::{Outcome, RetryClass};

pub(super) fn outcome(
    queue: &WorkQueue<Key>,
    limiter: &mut ExponentialRateLimiter<Key, Exponential>,
    controller: &'static str,
    key: &Key,
    outcome: Outcome,
    now: Instant,
) -> Result<(), DriverError> {
    match outcome {
        Outcome::Done
        | Outcome::Terminal { .. }
        | Outcome::Retry {
            class: RetryClass::Permanent,
        } => forget(queue, limiter, key),
        Outcome::Requeue { after } => {
            forget(queue, limiter, key);
            match queue.add_after(*key, now.checked_add(after).unwrap_or(now)) {
                Ok(()) | Err(QueueError::Shutdown) => {}
                Err(error) => return Err(DriverError::Queue { controller, error }),
            }
        }
        Outcome::Retry {
            class: RetryClass::Transient,
        } => match queue.add_rate_limited(*key, now, limiter) {
            Ok(()) | Err(QueueError::Shutdown) => {}
            Err(QueueError::MaxRetries) => forget(queue, limiter, key),
            Err(error) => return Err(DriverError::Queue { controller, error }),
        },
        Outcome::Blocked { until, .. } => match queue.add_after(*key, until) {
            Ok(()) | Err(QueueError::Shutdown) => {}
            Err(error) => return Err(DriverError::Queue { controller, error }),
        },
    }

    Ok(())
}

fn forget(
    queue: &WorkQueue<Key>,
    limiter: &mut ExponentialRateLimiter<Key, Exponential>,
    key: &Key,
) {
    queue.forget(key);
    limiter.forget(key);
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::Instant;

    use reconcile_core::key::{Key, Kind, Name, Namespace};
    use reconcile_queue::backoff::Exponential;
    use reconcile_queue::jobs::{WorkQueue, WorkQueueConfig};
    use reconcile_queue::throttle::{ExponentialRateLimiter, RateLimiter as _};

    use super::outcome;
    use crate::outcome::{Outcome, RetryClass};

    #[test]
    fn done_clears_retry_and_requeue_counts() {
        // ARRANGE
        let queue = WorkQueue::new(WorkQueueConfig::default());
        let mut limiter = ExponentialRateLimiter::new(Exponential::new(
            Duration::from_millis(5),
            Duration::from_secs(1),
        ));
        let key = Key::new(
            Namespace::new("default"),
            Kind::new("Test"),
            Name::new("a").unwrap(),
        );
        let now = Instant::now();
        outcome(
            &queue,
            &mut limiter,
            "test",
            &key,
            Outcome::Retry {
                class: RetryClass::Transient,
            },
            now,
        )
        .unwrap();

        // ACT
        let retries = queue.num_retries(&key);
        let requeues = limiter.num_requeues(&key);
        outcome(&queue, &mut limiter, "test", &key, Outcome::Done, now).unwrap();

        // ASSERT
        assert_eq!(retries, 1);
        assert_eq!(requeues, 1);
        assert_eq!(queue.num_retries(&key), 0);
        assert_eq!(limiter.num_requeues(&key), 0);
    }
}
