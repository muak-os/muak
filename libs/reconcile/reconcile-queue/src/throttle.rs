//! Per key retry delays backed by a [`Backoff`].

use core::hash::Hash;
use core::time::Duration;
use std::collections::HashMap;

use crate::backoff::Backoff;

/// Per key rate limiter used by the queue.
pub trait RateLimiter<K> {
    /// Clears the recorded attempts for a key.
    fn forget(&mut self, key: &K);
    /// Returns how many times a key has been requeued.
    fn num_requeues(&mut self, key: &K) -> u32;
    /// Returns the delay for the next requeue and records the attempt.
    fn when(&mut self, key: &K) -> Duration;
}

/// Rate limiter that grows the delay exponentially per key.
#[derive(Clone, Debug)]
pub struct ExponentialRateLimiter<K, B> {
    backoff: B,
    failures: HashMap<K, u32>,
}

impl<K, B> ExponentialRateLimiter<K, B> {
    /// Builds a rate limiter backed by a backoff strategy.
    #[must_use = "the rate limiter must be stored or used"]
    pub fn new(backoff: B) -> Self {
        Self {
            backoff,
            failures: HashMap::new(),
        }
    }
}

impl<K, B> RateLimiter<K> for ExponentialRateLimiter<K, B>
where
    K: Clone + Eq + Hash,
    B: Backoff,
{
    fn forget(&mut self, key: &K) {
        self.failures.remove(key);
    }

    fn num_requeues(&mut self, key: &K) -> u32 {
        self.failures.get(key).copied().unwrap_or_default()
    }

    fn when(&mut self, key: &K) -> Duration {
        let attempt: u32 = self.failures.get(key).copied().unwrap_or_default();
        let delay = self.backoff.next_delay(attempt);
        self.failures.insert(key.clone(), attempt.saturating_add(1));
        delay
    }
}
