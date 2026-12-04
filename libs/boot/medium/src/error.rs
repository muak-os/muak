//! Errors produced while reading the booted release version.

use std::path::Path;

use thiserror::Error;

/// Failure to read the booted release version.
#[derive(Debug, Error)]
#[expect(
    clippy::module_name_repetitions,
    reason = "MediumError is the canonical error type"
)]
pub enum MediumError<'a> {
    /// The version file could not be read.
    #[error("failed to read the booted version {}: {cause}", path.display())]
    Read {
        /// Path of the version file that failed to read.
        path: &'a Path,
        /// Underlying I/O error.
        cause: std::io::Error,
    },

    /// The version file holds no content once trimmed.
    #[error("booted version {} is empty", path.display())]
    Empty {
        /// Path of the empty version file.
        path: &'a Path,
    },
}
