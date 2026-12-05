//! Error types for network model operations.

use core::num::NonZeroI32;

use thiserror::Error;

/// Error returned by interface name validation.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NameError {
    /// The interface name was empty.
    #[error("invalid interface name: empty")]
    Empty,
    /// The interface name was longer than the maximum of 15 bytes.
    #[error("invalid interface name: longer than 15 bytes")]
    TooLong,
    /// The interface name contained a NUL byte.
    #[error("invalid interface name: contains a NUL byte")]
    Nul,
}

/// Error returned when a VLAN identifier is outside the usable range.
#[expect(
    clippy::module_name_repetitions,
    reason = "VlanIdError names the VlanId it rejects, so the repetition is intentional"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum VlanIdError {
    /// The VLAN identifier was outside the range of 1 through 4094.
    #[error("invalid VLAN identifier: {0} is outside 1..=4094")]
    OutOfRange(u16),
}

/// Errors reported by link monitoring.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LinkError {
    /// Link event buffer overran, so link events may have been lost.
    #[error("event buffer overran, events may be lost")]
    Overrun,
    /// Link monitor reported an error code.
    #[error("error code {0}")]
    Errno(NonZeroI32),
    /// Link event stream closed, so link events are no longer delivered.
    #[error("event stream closed")]
    Closed,
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::string::ToString as _;

    use super::*;

    #[test]
    fn failure_messages_match_the_monitor_contract() {
        // ARRANGE
        let overrun = LinkError::Overrun;
        let errno = LinkError::Errno(NonZeroI32::new(105_i32).expect("non-zero"));
        let closed = LinkError::Closed;

        // ACT
        let overrun_message = overrun.to_string();
        let errno_message = errno.to_string();
        let closed_message = closed.to_string();

        // ASSERT
        assert_eq!(overrun_message, "event buffer overran, events may be lost");
        assert_eq!(errno_message, "error code 105");
        assert_eq!(closed_message, "event stream closed");
    }
}
