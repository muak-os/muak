//! Error types for network model operations.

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
