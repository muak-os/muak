//! Atomic file replacement for Linux.
//!
//! The crate exposes [`AtomicFile`] for atomic single-file replacement and
//! [`AtomicSlot`] for atomic replacement that keeps the previous version. The
//! parent directory must already exist.
//!
//! # Examples
//!
//! ```
//! use std::io::Write as _;
//!
//! use fs_atomic_linux::{AtomicFile, DisallowOverwrite};
//!
//! let dir = tempfile::tempdir().expect("temp dir");
//! let path = dir.path().join("config.toml");
//! AtomicFile::new(&path, DisallowOverwrite)
//!     .write(|file| file.write_all(b"key = value\n"))
//!     .expect("write");
//! assert_eq!(std::fs::read_to_string(&path).expect("read"), "key = value\n");
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
mod file;
mod slot;
mod stream;
mod sys;

use std::path::{Path, PathBuf};

/// Overwrite policy for [`AtomicFile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overwrite {
    /// Replace an existing destination.
    Allow,
    /// Report an error when the destination already exists.
    Disallow,
}

/// Policy value that allows [`AtomicFile`] to replace the destination.
#[derive(Debug, Clone, Copy)]
pub struct AllowOverwrite;

/// Policy value that refuses to replace an existing destination.
#[derive(Debug, Clone, Copy)]
pub struct DisallowOverwrite;

impl From<AllowOverwrite> for Overwrite {
    fn from(_: AllowOverwrite) -> Self {
        Self::Allow
    }
}

impl From<DisallowOverwrite> for Overwrite {
    fn from(_: DisallowOverwrite) -> Self {
        Self::Disallow
    }
}

/// Result of a slot maintenance operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing had to be changed.
    Nothing,
    /// The live file was restored from the previous version after a crash.
    Recovered,
    /// The previous version was restored on request.
    Restored,
    /// A stale temporary file or a previous version was removed.
    Discarded,
}

/// Atomically replaces a file, so readers see either the old or the new content.
pub struct AtomicFile<'a> {
    pub(crate) path: &'a Path,
    pub(crate) overwrite: Overwrite,
    pub(crate) mode: Option<u32>,
}

/// Atomically replaces a file while keeping its previous version in `.old`.
///
/// At most one writer per path may be active at a time.
pub struct AtomicSlot<'a> {
    pub(crate) path: &'a Path,
    pub(crate) mode: Option<u32>,
}

/// Error returned by an atomic write or slot operation.
#[derive(Debug)]
pub enum AtomicError<E> {
    /// An I/O error occurred.
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// The filesystem or kernel does not support the required atomic operation.
    Unsupported {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Name of the missing feature.
        feature: &'static str,
    },
    /// The reader ended before the requested number of bytes was written.
    ShortRead {
        /// Destination path.
        path: PathBuf,
        /// Number of bytes the stream was expected to provide.
        expected: u64,
    },
    /// The user callback returned an error.
    User(E),
}

impl<E> AtomicError<E> {
    pub(crate) fn map_user<U>(self, map: impl FnOnce(E) -> AtomicError<U>) -> AtomicError<U> {
        match self {
            Self::Io { path, source } => AtomicError::Io { path, source },
            Self::Unsupported { path, feature } => AtomicError::Unsupported { path, feature },
            Self::ShortRead { path, expected } => AtomicError::ShortRead { path, expected },
            Self::User(error) => map(error),
        }
    }
}
