//! Store contract: reads, watches, applies, status writes, and deletes.

use reconcile_core::key::{Key, Kind};
use reconcile_core::meta::{ResourceVersion, Timestamp, Uid};

use crate::document::Document;
use crate::errors::StoreError;
use crate::events::WatchStream;
use crate::updates::StatusUpdate;
use crate::views::ResourceView;

/// Single writer entry point for stored resources.
pub trait Store {
    /// Adds a finalizer to the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the resource is missing, the precondition is stale, the resource is terminating, the finalizer set is full, or the lock is poisoned.
    fn add_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError>;

    /// Applies desired documents and returns what changed.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when a document is duplicated, invalid, or the wrong type, a terminating resource's spec changes, or the lock is poisoned.
    fn apply(&mut self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, StoreError>;

    /// Deletes the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the resource is missing, the precondition is stale, or the lock is poisoned.
    fn delete(
        &mut self,
        key: &Key,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<(), StoreError>;

    /// Returns the resource stored under `key`, or [`None`] when it is absent.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Poisoned` when the store's lock was poisoned.
    fn get(&self, key: &Key) -> Result<Option<ResourceView>, StoreError>;

    /// Returns every resource of `kind` the selector matches with the resource version the snapshot was taken at.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Poisoned` when the store's lock was poisoned.
    fn list(&self, kind: Kind, selector: &Selector) -> Result<ListResult, StoreError>;

    /// Removes a finalizer, completing a pending delete on the last one, where a finalizer that is not present is a no-op that reports the unchanged version.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the resource is missing, the precondition is stale, or the lock is poisoned.
    fn remove_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<FinalizerOutcome, StoreError>;

    /// Removes the watcher with `id` and drops its sender, which callers must do once they stop reading; unknown ids and the closed-stream id `0` are ignored.
    fn unsubscribe(&self, id: u64);

    /// Writes the status of the resource under `key`, returning the stored version when the status and `observed_generation` are both unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the resource is missing, the precondition is stale, the kind has no status subresource, `observed_generation` is ahead of the stored generation or behind the stored `observed_generation`, the status does not match the kind's status type, or the lock is poisoned.
    fn update_status(
        &mut self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError>;

    /// Streams events for `kind` after `from`, replaying the current state as `Added` when `from` is `ResourceVersion::default()`.
    #[must_use = "the watcher must be read"]
    fn watch(&self, kind: Kind, from: ResourceVersion) -> WatchStream;
}

/// Write precondition checked against the stored resource.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Precondition {
    /// Resource identifier the write is pinned to.
    pub uid: Option<Uid>,
    /// Resource version the write is pinned to.
    pub resource_version: Option<ResourceVersion>,
}

/// Snapshot of the resources matching a list query.
#[derive(Clone, Debug)]
pub struct ListResult {
    /// Resources matching the query in key order.
    pub items: Vec<ResourceView>,
    /// Store resource version the snapshot was taken at.
    pub resource_version: ResourceVersion,
}

/// Selector over stored resources, which matches every resource.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selector;

impl Selector {
    /// Returns a selector that matches every resource.
    #[must_use = "the selector must be passed to a list call"]
    pub const fn all() -> Self {
        Self
    }
}

/// Outcome of a successful [`Store::apply`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyResult {
    /// Keys created by the apply.
    pub created: Vec<Key>,
    /// Keys whose spec changed. An identical spec is a no-op and is not listed.
    pub updated: Vec<Key>,
    /// Always empty: the in-memory `apply` never deletes.
    pub deleted: Vec<Key>,
    /// Store resource version after the apply.
    pub resource_version: ResourceVersion,
}

/// Outcome of a successful [`Store::remove_finalizer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinalizerOutcome {
    /// The finalizer is no longer set and the resource remains stored; the version is unchanged when it was already absent.
    Updated(ResourceVersion),
    /// The last finalizer was removed and the terminating resource was deleted at this version.
    Removed(ResourceVersion),
}
