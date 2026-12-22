//! Error types for `sbolt` operations.

use thiserror::Error;

/// Error type for `sbolt` operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Error)]
pub enum SboltError {
    /// A static, context-only failure.
    #[error("{0}")]
    Context(&'static str),

    /// Storing key material atomically on disk failed.
    #[error("atomic key write failed: {0}")]
    Atomic(#[from] fs_atomic_linux::AtomicError<std::io::Error>),

    /// I/O error occurred.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// DER encoding or decoding error.
    #[error("DER error: {0}")]
    Der(#[from] der::Error),

    /// SPKI (`SubjectPublicKeyInfo`) error.
    #[error("SPKI error: {0}")]
    Spki(#[from] spki::Error),

    /// UKI metadata error.
    #[error("UKI error: {0}")]
    Uki(#[from] uki::error::UkiError),

    /// RSA error.
    #[error("RSA error: {0}")]
    Rsa(#[from] rsa::Error),

    /// PKCS#8 error.
    #[error("PKCS#8 error: {0}")]
    Pkcs8(#[from] rsa::pkcs8::Error),

    /// Signature error.
    #[error("signature error: {0}")]
    Signature(#[from] signature::Error),

    /// Certificate builder error.
    #[error("certificate error: {0}")]
    Certificate(#[from] x509_cert::builder::Error),

    /// Random generation error.
    #[error("random generation error: {0}")]
    Random(#[from] getrandom::Error),

    /// Invalid UEFI time.
    #[error("invalid UEFI time: {0}")]
    Time(#[from] uefi::runtime::TimeError),

    /// Firmware variable error.
    #[error("firmware variable error: {0}")]
    Firmware(#[from] firmware::error::FirmwareError),

    /// A firmware operation failed with static context.
    #[error("{context}: {source}")]
    FirmwareContext {
        /// Static description of the failed firmware operation.
        context: &'static str,
        /// Firmware error that caused the failure.
        #[source]
        source: firmware::error::FirmwareError,
    },

    /// Reading a firmware variable failed.
    #[error("read {name}: {source}")]
    ReadVariable {
        /// Name of the variable or query that failed.
        name: &'static str,
        /// Firmware error that caused the failure.
        #[source]
        source: firmware::error::FirmwareError,
    },

    /// An enrolled key was not found after enrollment.
    #[error("{key} is absent after enrollment")]
    KeyAbsent {
        /// Name of the key variable.
        key: &'static str,
    },

    /// An enrolled key does not contain the signing certificate.
    #[error("enrolled {key} does not contain the signing certificate")]
    KeyMismatch {
        /// Name of the key variable.
        key: &'static str,
    },

    /// A key is still enrolled after removal.
    #[error("firmware still reports an enrolled {key} after removal")]
    StillEnrolled {
        /// Name of the key variable.
        key: &'static str,
    },
}

/// Result type alias for `sbolt` operations.
pub type Result<T> = core::result::Result<T, SboltError>;
