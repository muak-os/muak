//! Status writes: replace the status without changing the generation.

use alloc::sync::Arc;

use reconcile_core::key::Key;
use reconcile_core::meta::{ResourceVersion, Timestamp};

use super::MemoryStore;
use crate::errors::{StoreError, invalid};
use crate::events::WatchEvent;
use crate::store::Precondition;
use crate::updates::StatusUpdate;
use crate::views::ResourceView;

pub(super) fn update(
    store: &mut MemoryStore,
    key: &Key,
    update: &StatusUpdate,
    precondition: Precondition,
    now: Timestamp,
) -> Result<ResourceVersion, StoreError> {
    let stored = store.resources.get(key).ok_or(StoreError::NotFound)?;
    MemoryStore::check(stored.as_ref(), precondition)?;
    if update.observed_generation < stored.meta().observed_generation {
        return Err(invalid("observed_generation", "StaleObservedGeneration"));
    }
    if update.observed_generation > stored.meta().generation {
        return Err(invalid("observed_generation", "AheadOfGeneration"));
    }
    let definition = store.definition(key.kind)?;
    if !definition.status() {
        return Err(invalid("status", "NoStatusSubresource"));
    }
    let Some(changed) = definition.status_changed(stored.as_ref(), update.status.as_ref()) else {
        return Err(StoreError::TypeMismatch);
    };
    if !changed && update.observed_generation == stored.meta().observed_generation {
        return Ok(stored.meta().resource_version);
    }

    let mut candidate = stored.clone_box();
    definition
        .set_status(candidate.as_mut(), update.status.as_ref())
        .ok_or(StoreError::TypeMismatch)?;

    let version = store.next_version();
    let meta = candidate.meta_mut();
    meta.resource_version = version;
    meta.observed_generation = update.observed_generation;
    meta.updated_at = now;

    let inserted = Arc::from(candidate);
    let new = ResourceView::shared(Arc::clone(&inserted));
    store.resources.insert(*key, inserted);
    store.record(key.kind, version, &WatchEvent::Modified { new });

    Ok(version)
}
