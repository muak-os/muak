//! No std, sans-io, allocation-free Btrfs filesystem-format core with optional
//! std and Linux runtime management APIs.
//!
//! Features split the no-std format core from the std and Linux runtime APIs:
//! - The `format` module and the crate-root [`format_with`], [`FormatConfig`] and
//!   [`WriteAt`] API (always available): builds a complete Btrfs filesystem
//!   without heap allocation or `unsafe`
//! - `std` (default): adds the [`format::format`] wrapper for
//!   `std::fs::File`
//! - `linux` (default, implies `std`): managing subvolumes (create, delete,
//!   list), managing quotas (enable, set limits, get usage), and scrubbing
//!   filesystems for integrity verification; these runtime modules use
//!   `unsafe` for ioctl calls

#![no_std]
#![feature(core_io)]
#![warn(missing_docs)]

#[cfg(any(feature = "linux", all(test, feature = "std")))]
extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod error;
pub mod format;
#[cfg(feature = "linux")]
pub mod ioctl;
#[cfg(feature = "linux")]
pub mod quota;
#[cfg(feature = "linux")]
pub mod scrub;
#[cfg(feature = "linux")]
pub mod subvolume;

/// Fixed-offset byte writer used by the filesystem-format core.
pub trait WriteAt {
    /// Flush all writes to the target.
    ///
    /// # Errors
    /// Returns an I/O error when the target cannot be synced.
    fn sync(&mut self) -> core::io::Result<()> {
        Ok(())
    }

    /// Write all of `data` starting at byte `offset`.
    ///
    /// # Errors
    /// Returns an I/O error when the target cannot accept the bytes.
    fn write_at(&mut self, offset: u64, data: &[u8]) -> core::io::Result<()>;
}

/// Filesystem identity and timestamp used to format a Btrfs filesystem.
#[derive(Debug, Clone, Copy)]
pub struct FormatConfig<'a> {
    /// Filesystem label, truncated to 255 bytes.
    pub label: &'a str,
    /// Filesystem UUID.
    pub fsid: [u8; 16],
    /// Chunk tree UUID.
    pub chunk_uuid: [u8; 16],
    /// Device UUID.
    pub dev_uuid: [u8; 16],
    /// Default subvolume UUID.
    pub fs_uuid: [u8; 16],
    /// Creation timestamp in seconds since the Unix epoch.
    pub timestamp: u64,
}

/// Format a target with a complete Btrfs filesystem.
///
/// The format core is no-std, sans-io, allocation-free and contains no
/// `unsafe`.
///
/// # Errors
/// Returns [`error::BtrfsError::DeviceTooSmall`] when the device is too small,
/// or an I/O error when writing or syncing the target fails.
pub fn format_with<W: WriteAt>(
    target: &mut W,
    device_size: u64,
    config: &FormatConfig<'_>,
) -> error::Result<()> {
    format::build(target, device_size, config)?;
    target.sync()?;
    Ok(())
}
