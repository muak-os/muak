//! Error type and shared result alias.

use thiserror::Error;

/// Errors returned by the `DHCPv4` message codec.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Error)]
pub enum DhcpProtoError {
    /// DHCP message does not fit the caller supplied buffer.
    #[error("DHCP message needs {required} bytes, buffer holds {capacity}")]
    MessageTooLong {
        /// Bytes the message requires.
        required: usize,
        /// Bytes the caller supplied.
        capacity: usize,
    },
    /// Received message is shorter than the fixed header and magic cookie.
    #[error("DHCP response too short ({0} bytes)")]
    ResponseTooShort(usize),
    /// Response carries a transaction ID from another exchange.
    #[error("DHCP response transaction ID mismatch")]
    XidMismatch,
    /// Response has no message type option.
    #[error("DHCP response missing message type option")]
    MissingMessageType,
    /// Response carries a message type the exchange did not expect.
    #[error("expected DHCP message type {expected}, got {got}")]
    MessageType {
        /// Message type the exchange expected.
        expected: u8,
        /// Message type the response carried.
        got: u8,
    },
    /// The server sent a NAK, so the client must acquire a lease from scratch.
    #[error("DHCP server sent NAK")]
    Nak,
}

/// Shared result type for `DHCPv4` codec operations.
pub type Result<T> = core::result::Result<T, DhcpProtoError>;

/// Maps a byte-access write failure into a `DHCPv4` codec error using `fallback_capacity` when no capacity is reported.
pub(crate) const fn from_write(
    error: byte_access::error::ByteAccessError,
    fallback_capacity: usize,
) -> DhcpProtoError {
    match error {
        byte_access::error::ByteAccessError::TooSmall { capacity, required } => {
            DhcpProtoError::MessageTooLong { required, capacity }
        }
        // Writes cannot truncate; treat overflow as a message no buffer can hold.
        byte_access::error::ByteAccessError::Overflow
        | byte_access::error::ByteAccessError::Truncated { .. } => DhcpProtoError::MessageTooLong {
            required: usize::MAX,
            capacity: fallback_capacity,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{DhcpProtoError, from_write};

    #[test]
    fn from_write_maps_too_small() {
        // ARRANGE
        let error = byte_access::error::ByteAccessError::TooSmall {
            capacity: 8,
            required: 16,
        };

        // ACT
        let mapped = from_write(error, 99);

        // ASSERT
        let DhcpProtoError::MessageTooLong { required, capacity } = mapped else {
            panic!("expected MessageTooLong");
        };
        assert_eq!(required, 16);
        assert_eq!(capacity, 8);
    }

    #[test]
    fn from_write_maps_overflow() {
        // ARRANGE
        let capacity = 32;

        // ACT
        let mapped = from_write(byte_access::error::ByteAccessError::Overflow, capacity);

        // ASSERT
        let DhcpProtoError::MessageTooLong {
            required,
            capacity: reported,
        } = mapped
        else {
            panic!("expected MessageTooLong");
        };
        assert_eq!(required, usize::MAX);
        assert_eq!(reported, capacity);
    }

    #[test]
    fn from_write_maps_truncated() {
        // ARRANGE
        let capacity = 32;

        // ACT
        let mapped = from_write(
            byte_access::error::ByteAccessError::Truncated {
                available: 1,
                required: 2,
            },
            capacity,
        );

        // ASSERT
        let DhcpProtoError::MessageTooLong {
            required,
            capacity: reported,
        } = mapped
        else {
            panic!("expected MessageTooLong");
        };
        assert_eq!(required, usize::MAX);
        assert_eq!(reported, capacity);
    }
}
