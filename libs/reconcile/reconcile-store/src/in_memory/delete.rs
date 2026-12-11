//! Two-phase delete: mark for deletion, then remove once finalizers clear.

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
        let version = store.next_version();
        let resource = store.resources.get_mut(key).ok_or(StoreError::NotFound)?;
        resource.meta_mut().resource_version = version;
        resource.meta_mut().updated_at = now;
        let deleted = ResourceView::new(resource.clone_box());
        store.resources.remove(key);
        store.record(key.kind, version, &WatchEvent::Deleted(deleted));

        return Ok(());
    }

    if !terminating {
        let old = ResourceView::new(stored.clone_box());
        let version = store.next_version();
        let resource = store.resources.get_mut(key).ok_or(StoreError::NotFound)?;
        resource.meta_mut().deletion_timestamp = Some(now);
        resource.meta_mut().resource_version = version;
        resource.meta_mut().updated_at = now;
        let new = ResourceView::new(resource.clone_box());
        store.record(key.kind, version, &WatchEvent::Modified { old, new });
    }

    Ok(())
}
