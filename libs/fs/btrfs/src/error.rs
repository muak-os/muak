//! Error types for the btrfs library.

#[cfg(feature = "linux")]
use alloc::string::String;
#[cfg(feature = "linux")]
use std::path::PathBuf;

#[cfg(feature = "linux")]
use rustix::io::Errno;
use thiserror::Error;

/// Errors that can occur in btrfs operations.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Error, Debug)]
pub enum BtrfsError {
    /// IO operation failed.
    #[error("IO error: {0}")]
    Io(#[from] core::io::Error),

    /// System call error.
    #[cfg(feature = "linux")]
    #[error("System error: {0}")]
    Errno(#[from] Errno),

    /// Block device inspection error.
    #[cfg(feature = "std")]
    #[error("Block device error: {0}")]
    Blockdev(#[from] blockdev::error::BlockdevError),

    /// Subvolume operation failed.
    #[cfg(feature = "linux")]
    #[error("Failed to {operation} subvolume {path}: {source}")]
    Subvolume {
        /// Operation being performed.
        operation: &'static str,
        /// Path to the subvolume.
        path: PathBuf,
        /// Underlying system error.
        source: Errno,
    },

    /// Quota enable failed.
    #[cfg(feature = "linux")]
    #[error("Failed to enable btrfs quota on {mount_point}: {source}")]
    QuotaEnable {
        /// Mount point path.
        mount_point: String,
        /// Underlying system error.
        source: Errno,
    },

    /// Quota limit failed.
    #[cfg(feature = "linux")]
    #[error("Failed to set quota limit on {path}: {source}")]
    QuotaLimit {
        /// Path to the subvolume.
        path: PathBuf,
        /// Underlying system error.
        source: Errno,
    },

    /// Quota usage lookup failed.
    #[cfg(feature = "linux")]
    #[error("Failed to read quota usage for {path}: {source}")]
    QuotaLookup {
        /// Path to the subvolume.
        path: PathBuf,
        /// Underlying system error.
        source: Errno,
    },

    /// Scrub operation failed.
    #[cfg(feature = "linux")]
    #[error("Failed to scrub {mount_point}: {source}")]
    Scrub {
        /// Mount point path.
        mount_point: String,
        /// Underlying system error.
        source: Errno,
    },

    /// Filesystem creation failed.
    #[error("Failed to create btrfs filesystem: {0}")]
    Mkfs(&'static str),

    /// Device too small.
    #[error("Device too small for btrfs: need at least {min_size} bytes, have {actual_size}")]
    DeviceTooSmall {
        /// Minimum required size in bytes.
        min_size: u64,
        /// Actual device size in bytes.
        actual_size: u64,
    },

    /// Invalid argument or state.
    #[error("{0}")]
    InvalidArgument(&'static str),
}

/// Result type alias for btrfs operations.
pub type Result<T> = core::result::Result<T, BtrfsError>;
