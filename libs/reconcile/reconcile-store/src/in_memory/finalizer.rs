//! Finalizer additions and removals, including completing a pending delete.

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
        return Err(StoreError::Conflict);
    }
    let stored_version = stored.meta().resource_version;
    let old = ResourceView::new(stored.clone_box());

    {
        let resource = store.resources.get_mut(key).ok_or(StoreError::NotFound)?;
        match resource.meta_mut().finalizers.insert(finalizer) {
            Ok(()) => {}
            Err(InsertError::Duplicate) => return Ok(stored_version),
            Err(InsertError::Full) => return Err(StoreError::Conflict),
        }
    }

    let version = store.next_version();
    let resource = store.resources.get_mut(key).ok_or(StoreError::NotFound)?;
    resource.meta_mut().resource_version = version;
    resource.meta_mut().updated_at = now;
    let new = ResourceView::new(resource.clone_box());
    store.record(key.kind, version, &WatchEvent::Modified { old, new });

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
    let old = ResourceView::new(stored.clone_box());

    {
        let resource = store.resources.get_mut(key).ok_or(StoreError::NotFound)?;
        resource.meta_mut().finalizers.remove(finalizer);
    }

    let version = store.next_version();
    let remove_now = {
        let resource = store.resources.get_mut(key).ok_or(StoreError::NotFound)?;
        let meta = resource.meta_mut();
        meta.resource_version = version;
        meta.updated_at = now;
        meta.finalizers.is_empty() && meta.deletion_timestamp.is_some()
    };

    let view = ResourceView::new(
        store
            .resources
            .get(key)
            .ok_or(StoreError::NotFound)?
            .clone_box(),
    );
    if remove_now {
        store.resources.remove(key);
        store.record(key.kind, version, &WatchEvent::Deleted(view));

        return Ok(FinalizerOutcome::Removed(version));
    }

    store.record(key.kind, version, &WatchEvent::Modified { old, new: view });

    Ok(FinalizerOutcome::Updated(version))
}
