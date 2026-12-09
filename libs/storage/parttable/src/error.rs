//! Error type and shared result alias.

use thiserror::Error;

use crate::mbr::error::MbrError;

/// Errors returned by parttable operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Error)]
pub enum ParttableError {
    /// Wraps underlying I/O failures.
    #[cfg(feature = "std")]
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Wraps underlying MBR encoding and decoding failures.
    #[error("MBR error: {0}")]
    Mbr(#[from] MbrError),

    /// Wraps underlying GPT encoding and decoding failures.
    #[error("GPT error: {0}")]
    Gpt(String),

    /// Reports invalid partition placement requests.
    #[error("Invalid partition placement: {0}")]
    InvalidPlacement(String),
}

/// Shared result type for parttable operations.
pub type Result<T> = core::result::Result<T, ParttableError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mbr_error_renders_with_the_mbr_prefix() {
        // ARRANGE
        let mbr_error = MbrError::BootSignature;

        // ACT
        let message = ParttableError::from(mbr_error).to_string();

        // ASSERT
        assert_eq!(message, "MBR error: invalid MBR boot signature");
    }
}
