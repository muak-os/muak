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
    /// resource is already terminating, or when the finalizer set is full, and
    /// [`StoreError::Poisoned`] when the shared lock was poisoned.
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
    /// twice, [`StoreError::Invalid`] when a document fails validation or the
    /// uid space is exhausted, [`StoreError::TypeMismatch`] when a spec does not
    /// match its kind, and [`StoreError::Poisoned`] when the shared lock was
    /// poisoned.
    fn apply(&mut self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, StoreError>;

    /// Deletes the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when no resource exists under `key`,
    /// [`StoreError::Conflict`] when `precondition` no longer matches, and
    /// [`StoreError::Poisoned`] when the shared lock was poisoned.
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
    /// Returns `StoreError::Poisoned` when the shared lock was poisoned.
    fn get(&self, key: &Key) -> Result<Option<ResourceView>, StoreError>;

    /// Returns every resource of `kind` the selector matches.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Poisoned` when the shared lock was poisoned.
    fn list(&self, kind: Kind, selector: &Selector) -> Result<Vec<ResourceView>, StoreError>;

    /// Removes a finalizer from the resource under `key`.
    ///
    /// Completes a pending deletion when the last finalizer is removed. Removing
    /// a finalizer that is not present is a no-op that reports
    /// [`FinalizerOutcome::Updated`] with the unchanged version.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when no resource exists under `key`,
    /// [`StoreError::Conflict`] when `precondition` no longer matches, and
    /// [`StoreError::Poisoned`] when the shared lock was poisoned.
    fn remove_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<FinalizerOutcome, StoreError>;

    /// Removes the watcher with `id` and drops its sender.
    ///
    /// Unknown ids and ids that were already removed are ignored. Id `0` is
    /// never a live watcher id: it identifies the closed stream handed out for
    /// a poisoned store. Callers own every stream they open and must call this
    /// once they stop reading.
    fn unsubscribe(&self, id: u64);

    /// Writes the status of the resource under `key`.
    ///
    /// Status ownership is enforced by the controller runtime, not by the store.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when no resource exists under `key`,
    /// [`StoreError::Conflict`] when `precondition` no longer matches,
    /// [`StoreError::TypeMismatch`] when the status does not match the kind, and
    /// [`StoreError::Invalid`] when the kind has no status subresource or when
    /// `observed_generation` is ahead of the stored generation, and
    /// [`StoreError::Poisoned`] when the shared lock was poisoned.
    fn update_status(
        &mut self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError>;

    /// Streams events for `kind` that happened after `from`.
    ///
    /// The stream reads from a bounded queue. A consumer that falls behind
    /// receives [`WatchEvent::Resync`](crate::events::WatchEvent::Resync) and
    /// must reread the current state. Events are never dropped silently without
    /// that marker.
    ///
    /// The caller owns the stream and must call [`Store::unsubscribe`] with its
    /// id once it stops reading. A store may also prune a watcher whose
    /// receiver is gone, but such pruning only happens on the next write of
    /// that kind.
    ///
    /// `ResourceVersion::default()` means "replay the current state as
    /// [`WatchEvent::Added`](crate::events::WatchEvent::Added) events", not
    /// "replay history after zero".
    ///
    /// The initial replay is terminated by a
    /// [`WatchEvent::Bookmark`](crate::events::WatchEvent::Bookmark) carrying the
    /// current resource version. A replay that cannot be served from retained
    /// history produces a
    /// [`WatchEvent::Resync`](crate::events::WatchEvent::Resync) first, so a
    /// replay-produced `Resync` is always followed by that bookmark.
    ///
    /// An overflow, meaning the consumer fell behind the bounded queue, also
    /// produces a `Resync`, but that one is not followed by a bookmark and the
    /// caller must reread the store to recover the state it missed.
    ///
    /// A poisoned shared store yields a closed stream instead of an error.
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
    /// Store resource version after the apply.
    pub resource_version: ResourceVersion,
}

/// Outcome of a successful [`Store::remove_finalizer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinalizerOutcome {
    /// The finalizer was removed and the resource remains stored with this
    /// resource version.
    Updated(ResourceVersion),
    /// The last finalizer was removed and the terminating resource was deleted.
    ///
    /// The resource version is the one the store assigned to the removal.
    Removed(ResourceVersion),
}
