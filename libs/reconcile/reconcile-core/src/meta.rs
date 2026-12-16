//! Resource metadata: identity, versions, ownership and lifecycle.

use crate::key::Key;
use crate::{finalizer, owner};

/// Stable identifier assigned by the store and never reused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uid(u64);

impl Uid {
    /// Wraps a raw identifier value.
    #[must_use = "the identifier must be stored or used"]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw identifier value.
    #[must_use = "callers need the raw value"]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Spec generation, incremented only when the spec changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Generation(u64);

impl Generation {
    /// Wraps a raw generation value.
    #[must_use = "the generation must be stored or used"]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw generation value.
    #[must_use = "callers need the raw value"]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Returns the next generation, saturating at the maximum.
    #[must_use = "the next generation must be stored or used"]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Store version, incremented on every write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceVersion(u64);

impl ResourceVersion {
    /// Wraps a raw resource version value.
    #[must_use = "the version must be stored or used"]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw resource version value.
    #[must_use = "callers need the raw value"]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Returns the next resource version, saturating at the maximum.
    #[must_use = "the next version must be stored or used"]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Milliseconds since boot, always supplied by the caller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(u64);

impl Timestamp {
    /// Wraps a raw timestamp value.
    #[must_use = "the timestamp must be stored or used"]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw timestamp value.
    #[must_use = "callers need the raw value"]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Metadata attached to every resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    /// Fully qualified identity of the resource.
    pub key: Key,
    /// Stable identifier assigned by the store.
    pub uid: Uid,
    /// Spec generation.
    pub generation: Generation,
    /// Store version, bumped on every write.
    pub resource_version: ResourceVersion,
    /// Generation the last status write described.
    pub observed_generation: Generation,
    /// Set when deletion starts, before finalizers are removed.
    pub deletion_timestamp: Option<Timestamp>,
    /// Finalizers that must run before the resource is deleted.
    pub finalizers: finalizer::Set,
    /// Owners of the resource, reserved and inert in this slice.
    pub owner_refs: owner::Set,
    /// Creation timestamp.
    pub created_at: Timestamp,
    /// Last update timestamp.
    pub updated_at: Timestamp,
}

impl Meta {
    /// Builds metadata for a freshly created resource.
    #[must_use = "the metadata must be stored or used"]
    pub fn new(key: Key, uid: Uid, created_at: Timestamp) -> Self {
        Self {
            key,
            uid,
            generation: Generation::new(1),
            resource_version: ResourceVersion::new(1),
            observed_generation: Generation::default(),
            deletion_timestamp: None,
            finalizers: finalizer::Set::default(),
            owner_refs: owner::Set::default(),
            created_at,
            updated_at: created_at,
        }
    }
}
