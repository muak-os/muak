//! Role-based LUKS2 and btrfs lifecycle for Muak encrypted volumes.
//!
//! The crate owns STATE and EPHEMERAL discovery, mapping, formatting,
//! mounting, quota, and teardown. ESP and key resolution stay in callers.

#![warn(missing_docs)]

pub mod discovery;
pub mod error;
pub mod fs;
pub mod luks;
