//! Btrfs filesystem creation and manipulation.
//!
//! Features split the std filesystem-formatting core from the Linux runtime
//! management APIs:
//! - `std` (default): creating Btrfs filesystems from scratch
//! - `linux` (default, implies `std`): managing subvolumes (create, delete,
//!   list), managing quotas (enable, set limits, get usage), and scrubbing
//!   filesystems for integrity verification

#![warn(missing_docs)]

pub mod error;
#[cfg(feature = "std")]
pub mod format;
#[cfg(feature = "linux")]
pub mod ioctl;
#[cfg(feature = "linux")]
pub mod quota;
#[cfg(feature = "linux")]
pub mod scrub;
#[cfg(feature = "linux")]
pub mod subvolume;
