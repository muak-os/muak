//! Error type and shared result alias.

use byte_access::error::ByteAccessError;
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

    /// An LBA or sector count does not fit its 32-bit on-disk field.
    #[error("MBR field value {0} does not fit in 32 bits")]
    FieldOutOfRange(u64),

    /// Wraps checked byte-slice encoding failures.
    #[error("byte access error: {0}")]
    ByteAccess(#[from] ByteAccessError),

    /// Wraps underlying I/O failures.
    #[error("I/O error: {0}")]
    Io(#[from] core::io::Error),
}

/// Shared result type for MBR operations.
pub type Result<T> = core::result::Result<T, MbrError>;
