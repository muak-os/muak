//! Status writes: replace the status without changing the generation.

use alloc::sync::Arc;

use reconcile_core::key::Key;
use reconcile_core::meta::{ResourceVersion, Timestamp};
use reconcile_core::text::{FieldPath, Reason};

use super::MemoryStore;
use crate::errors::StoreError;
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
        return Err(StoreError::Invalid {
            field: FieldPath::new("observed_generation"),
            reason: Reason::new("StaleObservedGeneration"),
        });
    }
    if update.observed_generation > stored.meta().generation {
        return Err(StoreError::Invalid {
            field: FieldPath::new("observed_generation"),
            reason: Reason::new("AheadOfGeneration"),
        });
    }
    let definition = store.definition(key.kind)?;
    if !definition.status() {
        return Err(StoreError::Invalid {
            field: FieldPath::new("status"),
            reason: Reason::new("NoStatusSubresource"),
        });
    }
    if update.status.as_ref().type_id() != definition.status_type() {
        return Err(StoreError::TypeMismatch);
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
