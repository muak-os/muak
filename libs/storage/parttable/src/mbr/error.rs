//! Error type and shared result alias.

use thiserror::Error;

/// Errors returned by MBR operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the MBR format name"
)]
#[derive(Debug, Error)]
pub enum MbrError {
    /// The sector is missing the canonical boot signature.
    #[error("invalid MBR boot signature")]
    BootSignature,

    /// Wraps underlying I/O failures.
    #[cfg(feature = "std")]
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Shared result type for MBR operations.
pub type Result<T> = core::result::Result<T, MbrError>;
