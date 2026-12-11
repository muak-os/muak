//! Watch replay and live event registration.

use std::sync::mpsc::{self, Sender};

use reconcile_core::key::Kind;
use reconcile_core::meta::ResourceVersion;

use super::{MemoryStore, Watcher};
use crate::events::{WatchEvent, WatchStream};
use crate::views::ResourceView;

pub(super) fn open(store: &MemoryStore, kind: Kind, from: ResourceVersion) -> WatchStream {
    let (sender, receiver) = mpsc::channel();
    let current = store.resource_version;

    replay(store, kind, from, current, &sender);
    if sender.send(WatchEvent::Bookmark(current)).is_ok() {
        store.watchers.borrow_mut().push(Watcher { kind, sender });
    }

    WatchStream::new(receiver)
}

fn replay(
    store: &MemoryStore,
    kind: Kind,
    from: ResourceVersion,
    current: ResourceVersion,
    sender: &Sender<WatchEvent>,
) {
    if from == ResourceVersion::default() {
        for resource in store
            .resources
            .values()
            .filter(|resource| resource.key().kind == kind)
        {
            let event = WatchEvent::Added(ResourceView::new(resource.clone_box()));
            let _send_result = sender.send(event);
        }
        return;
    }

    if from > current
        || store
            .history
            .front()
            .is_some_and(|entry| from.get().saturating_add(1) < entry.version.get())
    {
        let _send_result = sender.send(WatchEvent::Resync);
        return;
    }

    for entry in &store.history {
        if entry.kind == kind && entry.version > from {
            let _send_result = sender.send(entry.event.clone());
        }
    }
}
