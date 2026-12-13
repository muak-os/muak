//! Two-phase delete: mark for deletion, then remove once finalizers clear.

use alloc::sync::Arc;

use reconcile_core::key::Key;
use reconcile_core::meta::Timestamp;

use super::MemoryStore;
use crate::errors::StoreError;
use crate::events::WatchEvent;
use crate::store::Precondition;
use crate::views::ResourceView;

pub(super) fn run(
    store: &mut MemoryStore,
    key: &Key,
    precondition: Precondition,
    now: Timestamp,
) -> Result<(), StoreError> {
    let stored = store.resources.get(key).ok_or(StoreError::NotFound)?;
    MemoryStore::check(stored.as_ref(), precondition)?;
    let finalizers_empty = stored.meta().finalizers.is_empty();
    let terminating = stored.meta().deletion_timestamp.is_some();

    if finalizers_empty {
        let mut candidate = stored.clone_box();
        let version = store.next_version();
        let meta = candidate.meta_mut();
        meta.resource_version = version;
        meta.updated_at = now;
        let deleted = ResourceView::shared(Arc::from(candidate));
        store.resources.remove(key);
        store.record(key.kind, version, &WatchEvent::Deleted(deleted));

        return Ok(());
    }

    if !terminating {
        let old = ResourceView::shared(Arc::clone(stored));
        let mut candidate = stored.clone_box();
        let version = store.next_version();
        let meta = candidate.meta_mut();
        meta.deletion_timestamp = Some(now);
        meta.resource_version = version;
        meta.updated_at = now;
        let inserted = Arc::from(candidate);
        let new = ResourceView::shared(Arc::clone(&inserted));
        store.resources.insert(*key, inserted);
        store.record(key.kind, version, &WatchEvent::Modified { old, new });
    }

    Ok(())
}
