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
    /// Returns [`StoreError::NotFound`] when no resource exists under `key`,
    /// [`StoreError::Conflict`] when `precondition` no longer matches, when the
    /// resource is already terminating, or when the finalizer set is full.
    fn add_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError>;

    /// Applies desired documents and returns what changed.
    ///
    /// Duplicate identity is `(kind, name)`. Every document in this slice is
    /// placed in `DEFAULT_NAMESPACE`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Duplicate`] when the same `(kind, name)` appears
    /// twice, [`StoreError::Invalid`] when a document fails validation, and
    /// [`StoreError::TypeMismatch`] when a spec does not match its kind.
    fn apply(&mut self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, StoreError>;

    /// Deletes the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when no resource exists under `key` and
    /// [`StoreError::Conflict`] when `precondition` no longer matches.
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
    /// Currently infallible; reserved for a future persistent backend.
    fn get(&self, key: &Key) -> Result<Option<ResourceView>, StoreError>;

    /// Returns every resource of `kind` the selector matches.
    ///
    /// # Errors
    ///
    /// Currently infallible; reserved for a future persistent backend.
    fn list(&self, kind: Kind, selector: &Selector) -> Result<Vec<ResourceView>, StoreError>;

    /// Removes a finalizer from the resource under `key`.
    ///
    /// Completes a pending deletion when the last finalizer is removed.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when no resource exists under `key` and
    /// [`StoreError::Conflict`] when `precondition` no longer matches.
    fn remove_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError>;

    /// Writes the status of the resource under `key`.
    ///
    /// Status ownership is enforced by the controller runtime, not by the store.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when no resource exists under `key`,
    /// [`StoreError::Conflict`] when `precondition` no longer matches, and
    /// [`StoreError::TypeMismatch`] when the status does not match the kind.
    fn update_status(
        &mut self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError>;

    /// Streams events for `kind` that happened after `from`.
    ///
    /// The initial replay is terminated by a
    /// [`WatchEvent::Bookmark`](crate::events::WatchEvent::Bookmark) carrying the
    /// current resource version. A `Resync` is followed by a `Bookmark`
    /// carrying the current resource version.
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

/// Selector over stored resources.
///
/// The first slice has a single selector: it matches every resource.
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
    /// Global resource version after the apply.
    pub generation: u64,
}
