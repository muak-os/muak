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

    if from != ResourceVersion::default() && is_gap(store, kind, from, current) {
        publisher.resync();

        return stream;
    }

    replay(store, kind, from, &publisher);
    publisher.send(WatchEvent::Bookmark(current));
    store.watchers.borrow_mut().push(Watcher {
        id,
        kind,
        publisher,
    });

    stream
}

fn is_gap(
    store: &MemoryStore,
    kind: Kind,
    from: ResourceVersion,
    current: ResourceVersion,
) -> bool {
    if from > current {
        return true;
    }

    store.history.get(&kind).is_some_and(|ring| {
        ring.front()
            .is_some_and(|entry| from.get().saturating_add(1) < entry.version.get())
    })
}

fn replay(store: &MemoryStore, kind: Kind, from: ResourceVersion, publisher: &Publisher) {
    if from == ResourceVersion::default() {
        for resource in store
            .resources
            .values()
            .filter(|resource| resource.key().kind == kind)
        {
            let event = WatchEvent::Added(ResourceView::shared(Arc::clone(resource)));
            publisher.send(event);
        }

        return;
    }

    let Some(ring) = store.history.get(&kind) else {
        return;
    };
    for entry in ring.iter().filter(|entry| entry.version > from) {
        publisher.send(entry.event.clone());
    }
}
