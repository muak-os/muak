//! [`Store`] implementation sharing any store behind `Arc<Mutex<_>>`.

use alloc::sync::Arc;
use std::sync::{Mutex, MutexGuard, PoisonError};

use reconcile_core::key::{Key, Kind};
use reconcile_core::meta::{ResourceVersion, Timestamp};

use crate::document::Document;
use crate::errors::StoreError;
use crate::events::WatchStream;
use crate::store::{ApplyResult, Precondition, Selector, Store};
use crate::updates::StatusUpdate;
use crate::views::ResourceView;

impl<S: Store + Send> Store for Arc<Mutex<S>> {
    fn add_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        lock(self).add_finalizer(key, finalizer, precondition, now)
    }

    fn apply(&mut self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, StoreError> {
        lock(self).apply(documents, now)
    }

    fn delete(
        &mut self,
        key: &Key,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        lock(self).delete(key, precondition, now)
    }

    fn get(&self, key: &Key) -> Result<Option<ResourceView>, StoreError> {
        lock(self).get(key)
    }

    fn list(&self, kind: Kind, selector: &Selector) -> Result<Vec<ResourceView>, StoreError> {
        lock(self).list(kind, selector)
    }

    fn remove_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        lock(self).remove_finalizer(key, finalizer, precondition, now)
    }

    fn update_status(
        &mut self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        lock(self).update_status(key, status, precondition, now)
    }

    fn watch(&self, kind: Kind, from: ResourceVersion) -> WatchStream {
        lock(self).watch(kind, from)
    }
}

fn lock<S>(store: &Mutex<S>) -> MutexGuard<'_, S> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}
