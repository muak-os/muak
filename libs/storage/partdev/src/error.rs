//! Error types and shared result alias.

use parttable::gpt::error::GptError;
use thiserror::Error;

/// Errors returned by partdev operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Error)]
pub enum PartdevError {
    /// Wraps underlying I/O failures.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Wraps partition table encoding and decoding failures.
    #[error("partition table error: {0}")]
    Table(#[from] GptError),

    /// Wraps block device inspection failures.
    #[error("block device error: {0}")]
    Device(#[from] blockdev::error::BlockdevError),

    /// Reports a device smaller than one sector of its table.
    #[error("the disk size is smaller than one sector")]
    UnknownDeviceSize,
}

/// Shared result type for partdev operations.
pub type Result<T> = core::result::Result<T, PartdevError>;
