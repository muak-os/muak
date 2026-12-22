//! Pure queue and cache transition helpers shared by controller and executor loops.

use core::time::Duration;

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::identity::ResourceKey;

use crate::cache::Cache;
use crate::feed::Event;
use crate::scheduler::WorkQueue;

pub(super) fn apply_event(event: &Event, cache: &mut Cache, queue: &mut WorkQueue, now_ms: u64) {
    match *event {
        Event::Added {
            ref key,
            ref resource,
        }
        | Event::Modified {
            ref key,
            ref resource,
        } => {
            cache.insert(key.clone(), resource.clone());
            queue.enqueue(key.clone(), now_ms);
        }
        Event::Deleted { ref key, .. } => {
            cache.remove(key);
            queue.discard_pending(key);
        }
        Event::Bookmark { .. } => {}
    }
}

pub(super) fn find_kind(kinds: &[ResolvedKind], key: &ResourceKey) -> Option<ResolvedKind> {
    kinds
        .iter()
        .find(|kind| kind.api_version == key.api_version && kind.kind == key.kind)
        .cloned()
}

pub(super) fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}
