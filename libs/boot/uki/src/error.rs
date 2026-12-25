//! Error types for UKI and PE parsing.

use thiserror::Error;

/// Errors that can occur during UKI and PE parsing.
#[expect(
    clippy::module_name_repetitions,
    reason = "This is the primary error type for the uki crate"
)]
#[derive(Error, Debug)]
pub enum UkiError {
    /// The PE file is malformed or violates invariants.
    #[error("invalid PE: {0}")]
    InvalidPe(&'static str),

    /// An arithmetic overflow occurred.
    #[error("overflow: {0}")]
    Overflow(&'static str),

    /// An I/O error occurred while reading PE data.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Caller-provided header buffer is too small for the PE header bytes.
    #[error("PE header buffer too small: needs {needed} bytes, has {provided}")]
    BufferTooSmall {
        /// Required header length in bytes.
        needed: usize,
        /// Provided header buffer length in bytes.
        provided: usize,
    },

    /// PE `size_of_headers` is outside the supported header bounds.
    #[error("invalid PE: size of headers {size} outside [{min}, {max}]")]
    SizeOfHeaders {
        /// Declared `size_of_headers` in bytes.
        size: usize,
        /// Smallest accepted `size_of_headers` in bytes.
        min: usize,
        /// Largest accepted `size_of_headers` in bytes.
        max: usize,
    },
}

/// Result type alias for `uki` operations.
pub type Result<T> = core::result::Result<T, UkiError>;
