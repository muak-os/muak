//! Resource service trait and store-backed implementation.

use std::sync::{Mutex, MutexGuard, PoisonError};

use reconcile_core::key::{Key, Kind};
use reconcile_core::meta::{ResourceVersion, Timestamp};
use reconcile_store::document::Document;
use reconcile_store::events::WatchStream;
use reconcile_store::store::{ApplyResult, Precondition, Selector, Store};
use reconcile_store::updates::StatusUpdate;
use reconcile_store::views::ResourceView;

use crate::errors::ApiError;

/// Operations served to resource clients.
pub trait ResourceService: Send + Sync {
    /// Adds a finalizer to the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when no resource exists under `key` and
    /// [`ApiError::Conflict`] when `precondition` no longer matches, the
    /// resource is already terminating, or the finalizer set is full.
    fn add_finalizer(
        &self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, ApiError>;

    /// Applies desired documents and returns what changed.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Invalid`] when a document fails validation or is
    /// duplicated and [`ApiError::Internal`] when a spec does not match its kind.
    fn apply(&self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, ApiError>;

    /// Deletes the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when no resource exists under `key` and
    /// [`ApiError::Conflict`] when `precondition` no longer matches.
    fn delete(&self, key: &Key, precondition: Precondition, now: Timestamp)
    -> Result<(), ApiError>;

    /// Returns the resource stored under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when no resource exists under `key`.
    fn get(&self, key: &Key) -> Result<ResourceView, ApiError>;

    /// Returns every resource of `kind` the selector matches.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] when the backend cannot read the resources.
    fn list(&self, kind: Kind, selector: &Selector) -> Result<Vec<ResourceView>, ApiError>;

    /// Removes a finalizer from the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when no resource exists under `key` and
    /// [`ApiError::Conflict`] when `precondition` no longer matches.
    fn remove_finalizer(
        &self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, ApiError>;

    /// Writes the status of the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when no resource exists under `key`,
    /// [`ApiError::Conflict`] when `precondition` no longer matches, and
    /// [`ApiError::Internal`] when the status does not match the kind.
    fn update_status(
        &self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, ApiError>;

    /// Streams events for `kind` that happened after `from`.
    #[must_use = "the watcher must be read"]
    fn watch(&self, kind: Kind, from: ResourceVersion) -> WatchStream;
}

/// [`ResourceService`] over a store shared through a mutex.
pub struct StoreService<S: Store + Send> {
    store: Mutex<S>,
}

impl<S: Store + Send> StoreService<S> {
    /// Wraps a store in a service.
    #[must_use = "the service must be used"]
    pub const fn new(store: S) -> Self {
        Self {
            store: Mutex::new(store),
        }
    }

    fn lock(&self) -> MutexGuard<'_, S> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<S: Store + Send> ResourceService for StoreService<S> {
    fn add_finalizer(
        &self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, ApiError> {
        self.lock()
            .add_finalizer(key, finalizer, precondition, now)
            .map_err(ApiError::from)
    }

    fn apply(&self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, ApiError> {
        self.lock().apply(documents, now).map_err(ApiError::from)
    }

    fn delete(
        &self,
        key: &Key,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<(), ApiError> {
        self.lock()
            .delete(key, precondition, now)
            .map_err(ApiError::from)
    }

    fn get(&self, key: &Key) -> Result<ResourceView, ApiError> {
        self.lock()
            .get(key)
            .map_err(ApiError::from)?
            .ok_or(ApiError::NotFound)
    }

    fn list(&self, kind: Kind, selector: &Selector) -> Result<Vec<ResourceView>, ApiError> {
        self.lock().list(kind, selector).map_err(ApiError::from)
    }

    fn remove_finalizer(
        &self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, ApiError> {
        self.lock()
            .remove_finalizer(key, finalizer, precondition, now)
            .map_err(ApiError::from)
    }

    fn update_status(
        &self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, ApiError> {
        self.lock()
            .update_status(key, status, precondition, now)
            .map_err(ApiError::from)
    }

    fn watch(&self, kind: Kind, from: ResourceVersion) -> WatchStream {
        self.lock().watch(kind, from)
    }
}
