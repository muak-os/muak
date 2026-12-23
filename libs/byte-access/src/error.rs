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
