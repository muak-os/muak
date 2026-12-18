//! Dynamic resource store with validation, watch history, and persistence hooks.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod events;
pub mod failure;
mod rings;
mod snapshot;
pub mod store;
pub mod types;

/// Top-level API version written to persisted snapshot documents.
pub const SNAPSHOT_API_VERSION: &str = "muak.dev/v1";
