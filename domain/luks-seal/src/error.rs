//! Errors produced while sealing, pruning, or resolving LUKS keys.

use thiserror::Error;

/// Result alias over [`LuksSealError`].
pub type Result<T> = core::result::Result<T, LuksSealError>;

/// Failure from the LUKS seal, token, or key resolution paths.
#[derive(Debug, Error)]
#[expect(
    clippy::module_name_repetitions,
    reason = "LuksSealError is the canonical error type"
)]
pub enum LuksSealError {
    /// The LUKS2 header holds no TPM2 token to unseal.
    #[error("TPM2 unseal failed: no TPM2 token in the LUKS2 header")]
    NoToken,

    /// Every TPM2 token of the LUKS2 header failed to unseal.
    #[error("TPM2 unseal failed ({attempted} tokens tried): {reason}")]
    UnsealFailed {
        /// Number of tokens the unseal attempted.
        attempted: usize,
        /// Failure reported by the last attempted token.
        reason: String,
    },

    /// The TPM2 tokens of a device could not be read.
    #[error("Failed to read the TPM2 tokens of {device}")]
    ReadTokens {
        /// Device whose header failed to parse.
        device: String,
        /// Underlying LUKS2 error.
        #[source]
        source: luks2::error::Luks2Error,
    },

    /// The TPM2 tokens of a device could not be rewritten.
    #[error("Failed to rewrite the TPM2 tokens of {device}")]
    WriteTokens {
        /// Device whose header failed to rewrite.
        device: String,
        /// Underlying LUKS2 error.
        #[source]
        source: luks2::error::Luks2Error,
    },

    /// A TPM2 token could not be added to a device.
    #[error("Failed to add TPM2 token to {device}")]
    AddToken {
        /// Device that rejected the token.
        device: String,
        /// Underlying LUKS2 error.
        #[source]
        source: luks2::error::Luks2Error,
    },

    /// The sealed blob of a token could not be decoded.
    #[error("Failed to decode the TPM2 blob")]
    DecodeBlob(#[source] luks2::error::Luks2Error),

    /// The decoded blob is not a serialized TPM2 sealed blob.
    #[error("Failed to deserialize the TPM2 blob")]
    Deserialize(#[source] tpm2::error::Tpm2Error),

    /// The TPM2 refused to unseal the blob.
    #[error("Failed to unseal the LUKS key from TPM2")]
    Unseal(#[source] tpm2::error::Tpm2Error),

    /// The unsealed bytes are not a valid LUKS key.
    #[error("Failed to read the LUKS key")]
    InvalidKey(#[source] luks2::error::Luks2Error),

    /// The key could not be sealed to the TPM2.
    #[error("Failed to seal LUKS key to TPM2")]
    Seal(#[source] tpm2::error::Tpm2Error),

    /// The sealed blob could not be serialized for the LUKS2 token.
    #[error("Failed to serialize the TPM2 blob")]
    Serialize(#[source] tpm2::error::Tpm2Error),

    /// The TPM2 is available but the STATE partition was not found.
    #[error("STATE partition not found")]
    MissingState,

    /// No TPM2 is available and the ESP carries no LUKS key file.
    #[error("Failed to read the ESP LUKS key")]
    MissingEspKey,
}
