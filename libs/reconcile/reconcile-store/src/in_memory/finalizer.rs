//! Finalizer additions and removals, including completing a pending delete.

use alloc::sync::Arc;

use reconcile_core::bounded::InsertError;
use reconcile_core::key::Key;
use reconcile_core::meta::{ResourceVersion, Timestamp};

use super::MemoryStore;
use crate::errors::StoreError;
use crate::events::WatchEvent;
use crate::store::{FinalizerOutcome, Precondition};
use crate::views::ResourceView;

pub(super) fn add(
    store: &mut MemoryStore,
    key: &Key,
    finalizer: &'static str,
    precondition: Precondition,
    now: Timestamp,
) -> Result<ResourceVersion, StoreError> {
    let stored = store.resources.get(key).ok_or(StoreError::NotFound)?;
    MemoryStore::check(stored.as_ref(), precondition)?;
    if stored.meta().deletion_timestamp.is_some() {
        return Err(StoreError::Conflict {
            uid: stored.meta().uid,
            resource_version: stored.meta().resource_version,
        });
    }
    let stored_version = stored.meta().resource_version;
    let mut candidate = stored.clone_box();

    match candidate.meta_mut().finalizers.insert(finalizer) {
        Ok(()) => {}
        Err(InsertError::Duplicate) => return Ok(stored_version),
        Err(InsertError::Full) => {
            return Err(StoreError::Conflict {
                uid: stored.meta().uid,
                resource_version: stored.meta().resource_version,
            });
        }
    }

    let version = store.next_version();
    candidate.meta_mut().resource_version = version;
    candidate.meta_mut().updated_at = now;
    let inserted = Arc::from(candidate);
    let new = ResourceView::shared(Arc::clone(&inserted));
    store.resources.insert(*key, inserted);
    store.record(key.kind, version, &WatchEvent::Modified { new });

    Ok(version)
}

pub(super) fn remove(
    store: &mut MemoryStore,
    key: &Key,
    finalizer: &'static str,
    precondition: Precondition,
    now: Timestamp,
) -> Result<FinalizerOutcome, StoreError> {
    let stored = store.resources.get(key).ok_or(StoreError::NotFound)?;
    MemoryStore::check(stored.as_ref(), precondition)?;
    if !stored.meta().finalizers.contains(finalizer) {
        return Ok(FinalizerOutcome::Updated(stored.meta().resource_version));
    }
    let mut candidate = stored.clone_box();
    candidate.meta_mut().finalizers.remove(finalizer);

    let version = store.next_version();
    let meta = candidate.meta_mut();
    meta.resource_version = version;
    meta.updated_at = now;
    let remove_now = meta.finalizers.is_empty() && meta.deletion_timestamp.is_some();

    let inserted = Arc::from(candidate);
    let view = ResourceView::shared(Arc::clone(&inserted));
    if remove_now {
        store.resources.remove(key);
        store.record(key.kind, version, &WatchEvent::Deleted(view));

        return Ok(FinalizerOutcome::Removed(version));
    }

    store.resources.insert(*key, inserted);
    store.record(key.kind, version, &WatchEvent::Modified { new: view });

    Ok(FinalizerOutcome::Updated(version))
}
