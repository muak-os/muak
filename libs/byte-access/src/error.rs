//! Error type and shared result alias.

/// Failure returned by checked byte-slice reads and writes.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ByteAccessError {
    /// The source slice is shorter than the requested range.
    #[error("truncated: need {required} bytes, have {available}")]
    Truncated {
        /// Length of the source slice in bytes.
        available: usize,
        /// Required end offset in bytes, computed as `offset + size`.
        required: usize,
    },
    /// The destination slice is shorter than the requested range.
    #[error("buffer too small: need {required} bytes, capacity {capacity}")]
    TooSmall {
        /// Capacity of the destination slice in bytes.
        capacity: usize,
        /// Required end offset in bytes, computed as `offset + size`.
        required: usize,
    },
    /// The offset arithmetic overflowed.
    #[error("offset arithmetic overflow")]
    Overflow,
}

/// Shared result type for checked byte-slice operations.
pub type Result<T> = core::result::Result<T, ByteAccessError>;

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::borrow::ToOwned as _;
    use alloc::format;

    use super::*;

    #[test]
    fn error_messages_describe_the_failure() {
        // ARRANGE
        let truncated = ByteAccessError::Truncated {
            available: 2,
            required: 5,
        };
        let too_small = ByteAccessError::TooSmall {
            capacity: 2,
            required: 5,
        };
        let overflow = ByteAccessError::Overflow;

        // ACT
        let messages = (
            format!("{truncated}"),
            format!("{too_small}"),
            format!("{overflow}"),
        );

        // ASSERT
        assert_eq!(
            messages,
            (
                "truncated: need 5 bytes, have 2".to_owned(),
                "buffer too small: need 5 bytes, capacity 2".to_owned(),
                "offset arithmetic overflow".to_owned(),
            )
        );
    }
}
