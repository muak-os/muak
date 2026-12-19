//! Resource identity key and optimistic concurrency precondition.

/// Fully qualified identity of a wire resource.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceKey {
    /// API version of the kind.
    pub api_version: String,
    /// Kind of the resource.
    pub kind: String,
    /// Resource name; must be non-empty literal URI-safe ASCII when used in request paths.
    pub name: String,
}

/// UID and resource version pins sent as query preconditions on writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Precondition {
    /// Expected resource UID.
    pub uid: u64,
    /// Expected resource version.
    pub resource_version: u64,
}
