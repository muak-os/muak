//! Errors produced while reading the booted medium.

use std::path::PathBuf;

use thiserror::Error;

/// Failure to read a file carried by the booted medium.
#[derive(Debug, Error)]
#[expect(
    clippy::module_name_repetitions,
    reason = "MediumError is the canonical error type"
)]
pub enum MediumError {
    /// The file could not be read.
    #[error("failed to read {}: {cause}", path.display())]
    Read {
        /// Path of the file that failed to read.
        path: PathBuf,
        /// Underlying I/O error.
        cause: std::io::Error,
    },

    /// The booted version file holds no content once trimmed.
    #[error("booted version {} is empty", path.display())]
    Empty {
        /// Path of the empty version file.
        path: PathBuf,
    },
}
