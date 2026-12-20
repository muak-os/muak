//! JSON resource schema, definition, registry, and resource model for reconciled.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod clock;
pub mod columns;
mod conditions;
pub mod definition;
pub mod failure;
pub mod meta;
pub mod name;
pub mod number;
pub mod object;
pub mod registry;
pub mod schema;
pub mod text;

/// Persisted snapshot format API version.
pub const SNAPSHOT_API_VERSION: &str = "reconcile.dev/v1";
