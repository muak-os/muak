//! Error type and shared result alias.

use std::io;

use net_sys_linux::error::NetSysError;
use thiserror::Error;

/// Errors reported by the raw `ICMPv6` socket adapter.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Error)]
pub enum Icmpv6Error {
    /// A shared Linux network primitive failed.
    #[error(transparent)]
    Sys(#[from] NetSysError),
    /// The `ICMP6_FILTER` option length does not fit the `socklen_t` range.
    #[error("ICMP6_FILTER length exceeds socklen_t range")]
    InvalidFilter,
}

impl From<io::Error> for Icmpv6Error {
    fn from(source: io::Error) -> Self {
        Self::Sys(NetSysError::Io(source))
    }
}

impl From<Icmpv6Error> for io::Error {
    fn from(error: Icmpv6Error) -> Self {
        match error {
            Icmpv6Error::Sys(source) => source.into(),
            Icmpv6Error::InvalidFilter => io::Error::new(
                io::ErrorKind::InvalidInput,
                "ICMP6_FILTER length exceeds socklen_t range",
            ),
        }
    }
}

/// Shared result type for raw `ICMPv6` socket adapter operations.
pub type Result<T> = core::result::Result<T, Icmpv6Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_invalid_name_converts_to_invalid_input() {
        // ARRANGE
        let error = Icmpv6Error::from(NetSysError::InvalidName);

        // ACT
        let error = io::Error::from(error);

        // ASSERT
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            "device name must be non empty and shorter than IFNAMSIZ"
        );
    }

    #[test]
    fn invalid_filter_converts_to_invalid_input() {
        // ARRANGE
        let error = Icmpv6Error::InvalidFilter;

        // ACT
        let error = io::Error::from(error);

        // ASSERT
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            "ICMP6_FILTER length exceeds socklen_t range"
        );
    }

    #[test]
    fn io_conversion_keeps_the_source_kind() {
        // ARRANGE
        let source = io::Error::from(io::ErrorKind::PermissionDenied);

        // ACT
        let error = io::Error::from(Icmpv6Error::from(source));

        // ASSERT
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
}
