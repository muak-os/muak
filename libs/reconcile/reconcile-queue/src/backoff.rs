//! Capped exponential backoff shared by queue retries and reconnect loops.

/// Computes the capped exponential backoff delay for a zero-based exponent.
#[must_use = "computes a backoff delay"]
pub fn delay_ms(base_ms: u64, max_ms: u64, exponent: u32) -> u64 {
    let factor = 1_u64.checked_shl(exponent).unwrap_or(u64::MAX);

    base_ms.saturating_mul(factor).min(max_ms)
}
