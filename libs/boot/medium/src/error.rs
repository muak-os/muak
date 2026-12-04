//! Errors produced while reading the booted release version.

use std::path::Path;

/// Failure to read the booted release version.
#[expect(
    clippy::error_impl_error,
    reason = "Error is the canonical error type of the medium crate"
)]
#[derive(Debug, thiserror::Error)]
pub enum Error<'a> {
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
