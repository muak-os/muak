//! Watch replay and live event registration.

use alloc::sync::Arc;

use reconcile_core::key::Kind;
use reconcile_core::meta::ResourceVersion;

use super::{MemoryStore, Watcher};
use crate::events::{Publisher, QUEUE_CAPACITY, WatchEvent, WatchStream};
use crate::views::ResourceView;

pub(super) fn open(store: &MemoryStore, kind: Kind, from: ResourceVersion) -> WatchStream {
    let id = store.next_watcher.get();
    store.next_watcher.set(id.wrapping_add(1));

    let replayed = if from == ResourceVersion::default() {
        store
            .resources
            .values()
            .filter(|resource| resource.key().kind == kind)
            .count()
    } else {
        0
    };
    let (publisher, stream) = WatchStream::open(id, QUEUE_CAPACITY.saturating_add(replayed));
    let current = store.resource_version;

    replay(store, kind, from, current, &publisher);
    publisher.send(current, WatchEvent::Bookmark(current));
    store.watchers.borrow_mut().push(Watcher {
        id,
        kind,
        publisher,
    });

    stream
}

fn replay(
    store: &MemoryStore,
    kind: Kind,
    from: ResourceVersion,
    current: ResourceVersion,
    publisher: &Publisher,
) {
    if from == ResourceVersion::default() {
        for resource in store
            .resources
            .values()
            .filter(|resource| resource.key().kind == kind)
        {
            let event = WatchEvent::Added(ResourceView::shared(Arc::clone(resource)));
            publisher.send(current, event);
        }
        return;
    }

    if from > current
        || store
            .history
            .front()
            .is_some_and(|entry| from.get().saturating_add(1) < entry.version.get())
    {
        publisher.send(current, WatchEvent::Resync);
        return;
    }

    for entry in &store.history {
        if entry.kind == kind && entry.version > from {
            publisher.send(entry.version, entry.event.clone());
        }
    }
}
