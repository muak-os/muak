//! Deterministic token-bucket rate limiter using an explicit millisecond clock.

/// Deterministic token bucket using an explicit millisecond clock.
pub struct TokenBucket {
    rate_per_sec: u64,
    burst: u64,
    tokens: u64,
    remainder: u64,
    last_refill_ms: u64,
}

impl TokenBucket {
    /// Creates a full bucket with the given tokens-per-second rate and burst capacity.
    #[must_use = "creates a token bucket value"]
    pub const fn new(rate_per_sec: u64, burst: u64, now_ms: u64) -> Self {
        Self {
            rate_per_sec,
            burst,
            tokens: burst,
            remainder: 0,
            last_refill_ms: now_ms,
        }
    }

    /// Returns the configured tokens-per-second rate.
    #[must_use = "reports the configured rate"]
    pub const fn rate_per_sec(&self) -> u64 {
        self.rate_per_sec
    }

    /// Returns the configured burst capacity.
    #[must_use = "reports the configured burst"]
    pub const fn burst(&self) -> u64 {
        self.burst
    }

    /// Refills the bucket up to `now_ms` and returns the available token count.
    pub const fn available(&mut self, now_ms: u64) -> u64 {
        self.refill(now_ms);

        self.tokens
    }

    /// Consumes one token at `now_ms` if available.
    pub const fn try_acquire(&mut self, now_ms: u64) -> bool {
        self.refill(now_ms);
        if self.tokens == 0 {
            return false;
        }
        self.tokens = self.tokens.saturating_sub(1);

        true
    }

    const fn refill(&mut self, now_ms: u64) {
        if now_ms <= self.last_refill_ms {
            return;
        }
        let elapsed_ms = now_ms.saturating_sub(self.last_refill_ms);
        self.last_refill_ms = now_ms;
        if self.tokens >= self.burst {
            self.remainder = 0;
            return;
        }
        if self.rate_per_sec == 0 {
            return;
        }
        let scaled = elapsed_ms.saturating_mul(self.rate_per_sec);
        let total = scaled.saturating_add(self.remainder);
        let gained = match total.checked_div(1000) {
            Some(value) => value,
            None => 0,
        };
        self.remainder = total.saturating_sub(gained.saturating_mul(1000));
        let room = self.burst.saturating_sub(self.tokens);

        if gained >= room {
            self.tokens = self.burst;
            self.remainder = 0;
        } else {
            self.tokens = self.tokens.saturating_add(gained);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TokenBucket;

    #[test]
    fn starts_full_and_exhausts_burst() {
        // ARRANGE
        let mut bucket = TokenBucket::new(1, 2, 0);

        // ACT
        let first = bucket.try_acquire(0);
        let second = bucket.try_acquire(0);
        let third = bucket.try_acquire(0);
        let available = bucket.available(0);

        // ASSERT
        assert!(first);
        assert!(second);
        assert!(!third);
        assert_eq!(available, 0);
    }

    #[test]
    fn refills_at_configured_rate_with_explicit_time() {
        // ARRANGE
        let mut bucket = TokenBucket::new(2, 3, 0);
        bucket.try_acquire(0);
        bucket.try_acquire(0);
        bucket.try_acquire(0);

        // ACT
        let early = bucket.try_acquire(499);
        let due = bucket.try_acquire(500);
        let same_time = bucket.try_acquire(500);
        let later = bucket.try_acquire(1500);
        let second_later = bucket.try_acquire(1500);
        let exhausted = bucket.try_acquire(1500);

        // ASSERT
        assert!(!early);
        assert!(due);
        assert!(!same_time);
        assert!(later);
        assert!(second_later);
        assert!(!exhausted);
    }

    #[test]
    fn refill_caps_at_burst() {
        // ARRANGE
        let mut bucket = TokenBucket::new(10, 2, 0);
        bucket.try_acquire(0);
        bucket.try_acquire(0);

        // ACT
        let available = bucket.available(10_000);
        let first = bucket.try_acquire(10_000);
        let second = bucket.try_acquire(10_000);
        let third = bucket.try_acquire(10_000);

        // ASSERT
        assert_eq!(available, 2);
        assert!(first);
        assert!(second);
        assert!(!third);
    }

    #[test]
    fn zero_rate_never_refills() {
        // ARRANGE
        let mut bucket = TokenBucket::new(0, 1, 0);

        // ACT
        let initial = bucket.try_acquire(0);
        let later = bucket.try_acquire(1_000_000);

        // ASSERT
        assert!(initial);
        assert!(!later);
        assert_eq!(bucket.rate_per_sec(), 0);
        assert_eq!(bucket.burst(), 1);
    }

    #[test]
    fn zero_burst_never_acquires() {
        // ARRANGE
        let mut bucket = TokenBucket::new(10, 0, 0);

        // ACT
        let result = bucket.try_acquire(1_000_000);
        let available = bucket.available(1_000_000);

        // ASSERT
        assert!(!result);
        assert_eq!(available, 0);
    }

    #[test]
    fn backwards_time_does_not_refill_or_rewind() {
        // ARRANGE
        let mut bucket = TokenBucket::new(1, 1, 1000);

        // ACT
        let initial = bucket.try_acquire(1000);
        let backwards = bucket.try_acquire(500);
        let almost = bucket.try_acquire(1999);
        let due = bucket.try_acquire(2000);

        // ASSERT
        assert!(initial);
        assert!(!backwards);
        assert!(!almost);
        assert!(due);
    }

    #[test]
    fn large_elapsed_time_saturates() {
        // ARRANGE
        let mut bucket = TokenBucket::new(u64::MAX, 2, 0);
        bucket.try_acquire(0);

        // ACT
        let available = bucket.available(u64::MAX);
        let result = bucket.try_acquire(u64::MAX);

        // ASSERT
        assert_eq!(available, 2);
        assert!(result);
    }

    #[test]
    fn available_tracks_accumulated_tokens() {
        // ARRANGE
        let mut bucket = TokenBucket::new(4, 2, 0);

        // ACT
        let initial = bucket.available(0);
        bucket.try_acquire(0);
        let consumed = bucket.available(0);
        let refilled = bucket.available(250);

        // ASSERT
        assert_eq!(initial, 2);
        assert_eq!(consumed, 1);
        assert_eq!(refilled, 2);
    }
}
