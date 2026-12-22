//! Error type and shared result alias.

use std::io;

use net_sys_linux::error::NetSysError;
use thiserror::Error;

/// Errors reported by the `AF_PACKET` socket adapter.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Error)]
pub enum AfpacketError {
    /// A shared Linux network primitive failed.
    #[error(transparent)]
    Sys(#[from] NetSysError),
    /// The interface index does not fit the `sockaddr_ll` index field.
    #[error("interface index exceeds i32 range")]
    IndexOverflow,
    /// The descriptor is not a bound `AF_PACKET` socket.
    #[error("socket is not bound to an AF_PACKET device")]
    NotBound,
}

impl From<io::Error> for AfpacketError {
    fn from(source: io::Error) -> Self {
        Self::Sys(NetSysError::Io(source))
    }
}

impl From<AfpacketError> for io::Error {
    fn from(error: AfpacketError) -> Self {
        match error {
            AfpacketError::Sys(source) => source.into(),
            AfpacketError::IndexOverflow => io::Error::new(
                io::ErrorKind::InvalidData,
                "interface index exceeds i32 range",
            ),
            AfpacketError::NotBound => io::Error::new(
                io::ErrorKind::InvalidInput,
                "socket is not bound to an AF_PACKET device",
            ),
        }
    }
}

/// Shared result type for `AF_PACKET` socket adapter operations.
pub type Result<T> = core::result::Result<T, AfpacketError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_invalid_name_converts_to_invalid_input() {
        // ARRANGE
        let error = AfpacketError::from(NetSysError::InvalidName);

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
    fn crate_variants_convert_to_their_io_kinds() {
        // ARRANGE
        let index_overflow = AfpacketError::IndexOverflow;
        let not_bound = AfpacketError::NotBound;

        // ACT
        let index_overflow = io::Error::from(index_overflow);
        let not_bound = io::Error::from(not_bound);

        // ASSERT
        assert_eq!(index_overflow.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            index_overflow.to_string(),
            "interface index exceeds i32 range"
        );
        assert_eq!(not_bound.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            not_bound.to_string(),
            "socket is not bound to an AF_PACKET device"
        );
    }

    #[test]
    fn io_conversion_keeps_the_source_kind() {
        // ARRANGE
        let source = io::Error::from(io::ErrorKind::PermissionDenied);

        // ACT
        let error = io::Error::from(AfpacketError::from(source));

        // ASSERT
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
}
