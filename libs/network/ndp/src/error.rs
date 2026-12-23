//! Error type and shared result alias.

use bytewise::error::BytewiseError;
use thiserror::Error;

/// Errors returned by `ICMPv6` codec operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum NdpError {
    /// Message or option is shorter than its declared or minimum length.
    #[error("truncated ICMPv6 data: {0} bytes available, {1} bytes required")]
    Truncated(usize, usize),
    /// Message type does not match the message that was requested.
    #[error("unexpected ICMPv6 type {0}")]
    WrongType(u8),
    /// Caller supplied buffer cannot hold the message.
    #[error("buffer too small: {0} bytes required")]
    TooSmall(usize),
    /// A length does not fit the field that must carry it.
    ///
    /// The value is the offending option length in 8 byte units, as RFC 4861 option length fields count 8 byte units.
    #[error("length {0} does not fit its length field")]
    LengthOverflow(usize),
    /// Offset arithmetic overflowed while locating a field.
    #[error("offset arithmetic overflow")]
    Overflow,
}

impl From<BytewiseError> for NdpError {
    fn from(error: BytewiseError) -> Self {
        match error {
            BytewiseError::Truncated {
                available,
                required,
            } => Self::Truncated(available, required),
            BytewiseError::TooSmall { required, .. } => Self::TooSmall(required),
            BytewiseError::Overflow => Self::Overflow,
        }
    }
}

/// Shared result type for `ICMPv6` codec operations.
pub type Result<T> = core::result::Result<T, NdpError>;

#[cfg(test)]
mod tests {
    use bytewise::error::BytewiseError;

    use super::NdpError;

    #[test]
    fn maps_bytewise_errors_to_matching_variants() {
        // ARRANGE
        let truncated = BytewiseError::Truncated {
            available: 4,
            required: 8,
        };
        let too_small = BytewiseError::TooSmall {
            capacity: 4,
            required: 8,
        };

        // ACT
        let mapped = (
            NdpError::from(truncated),
            NdpError::from(too_small),
            NdpError::from(BytewiseError::Overflow),
        );

        // ASSERT
        assert_eq!(
            mapped,
            (
                NdpError::Truncated(4, 8),
                NdpError::TooSmall(8),
                NdpError::Overflow,
            )
        );
    }
}
