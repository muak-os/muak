//! Resource identity key and precondition re-exported from the shared client crate.

use reconcile_client::wire::identity::{
    Precondition as WirePrecondition, ResourceKey as WireResourceKey,
};

/// UID and resource version pins sent as query preconditions on writes.
pub type Precondition = WirePrecondition;

/// Fully qualified identity of a wire resource.
pub type ResourceKey = WireResourceKey;
