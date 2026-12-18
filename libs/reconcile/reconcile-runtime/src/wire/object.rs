//! Generic wire resource re-exported from the shared client crate.

use reconcile_client::wire::object::Resource as WireResource;

/// Parsed wire resource wrapping the raw JSON object.
pub type Resource = WireResource;
