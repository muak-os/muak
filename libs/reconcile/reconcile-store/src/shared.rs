//! Shared store handle serialising every operation through one mutex.

use std::sync::{Mutex, MutexGuard};

use reconcile_core::key::{Key, Kind};
use reconcile_core::meta::{ResourceVersion, Timestamp};

use crate::document::Document;
use crate::errors::StoreError;
use crate::events::WatchStream;
use crate::store::{ApplyResult, FinalizerOutcome, ListResult, Precondition, Selector, Store};
use crate::updates::StatusUpdate;
use crate::views::ResourceView;

/// Handle that serialises every store operation through one mutex.
#[derive(Debug)]
pub struct StoreHandle<S> {
    inner: Mutex<S>,
}

impl<S: Store> StoreHandle<S> {
    /// Wraps `store` so every call locks it.
    #[must_use = "the shared store must be used"]
    pub const fn new(store: S) -> Self {
        Self {
            inner: Mutex::new(store),
        }
    }

    /// Adds a finalizer to the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the wrapped store rejects the call or the lock is poisoned.
    pub fn add_finalizer(
        &self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        self.lock()?
            .add_finalizer(key, finalizer, precondition, now)
    }

    /// Applies desired documents and returns what changed.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the wrapped store rejects the call or the lock is poisoned.
    pub fn apply(&self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, StoreError> {
        self.lock()?.apply(documents, now)
    }

    /// Deletes the resource under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the wrapped store rejects the call or the lock is poisoned.
    pub fn delete(
        &self,
        key: &Key,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        self.lock()?.delete(key, precondition, now)
    }

    /// Returns the resource stored under `key`, or [`None`] when it is absent.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Poisoned` when the lock is poisoned.
    pub fn get(&self, key: &Key) -> Result<Option<ResourceView>, StoreError> {
        self.lock()?.get(key)
    }

    /// Returns every resource of `kind` the selector matches with the resource version the snapshot was taken at.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Poisoned` when the lock is poisoned.
    pub fn list(&self, kind: Kind, selector: &Selector) -> Result<ListResult, StoreError> {
        self.lock()?.list(kind, selector)
    }

    /// Removes a finalizer, completing a pending delete on the last one.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the wrapped store rejects the call or the lock is poisoned.
    pub fn remove_finalizer(
        &self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<FinalizerOutcome, StoreError> {
        self.lock()?
            .remove_finalizer(key, finalizer, precondition, now)
    }

    /// Removes the watcher with `id`, ignoring unknown ids and a poisoned lock.
    pub fn unsubscribe(&self, id: u64) {
        if let Ok(store) = self.lock() {
            store.unsubscribe(id);
        }
    }

    /// Writes the status of the resource under `key`, returning the stored version when the status and `observed_generation` are both unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the wrapped store rejects the call or the lock is poisoned.
    pub fn update_status(
        &self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        self.lock()?.update_status(key, status, precondition, now)
    }

    /// Streams events for `kind` after `from`, returning a closed stream when the lock is poisoned.
    #[must_use = "the watcher must be read"]
    pub fn watch(&self, kind: Kind, from: ResourceVersion) -> WatchStream {
        match self.lock() {
            Ok(store) => store.watch(kind, from),
            Err(_error) => WatchStream::closed(0),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, S>, StoreError> {
        self.inner.lock().map_err(|_error| StoreError::Poisoned)
    }
}
