//! Pure executor queue and cache transition helpers.

use crate::discovery::ResolvedKind;
use crate::feed::Event;
use crate::scheduler::WorkQueue;
use crate::wire::identity::ResourceKey;
use crate::wire::store::Cache;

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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{apply_event, find_kind};
    use crate::discovery::{Cardinality, ResolvedKind};
    use crate::feed::Event;
    use crate::scheduler::WorkQueue;
    use crate::wire::identity::ResourceKey;
    use crate::wire::object::Resource;
    use crate::wire::store::Cache;

    fn key(name: &str) -> ResourceKey {
        ResourceKey {
            api_version: "example.test/v1".to_owned(),
            kind: "Widget".to_owned(),
            name: name.to_owned(),
        }
    }

    fn resource(name: &str, resource_version: u64) -> Resource {
        Resource::parse(json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": name,
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": resource_version,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {}
        }))
        .unwrap()
    }

    fn kind(name: &str) -> ResolvedKind {
        ResolvedKind {
            api_version: "example.test/v1".to_owned(),
            kind: name.to_owned(),
            plural: format!("{}s", name.to_lowercase()),
            singular: name.to_lowercase(),
            short_names: Vec::new(),
            status: true,
            conditions: false,
            cardinality: Cardinality::Many,
            print_columns: Vec::new(),
        }
    }

    #[test]
    fn apply_event_dedups_and_deleted_clears_cache_without_queueing() {
        // ARRANGE
        let mut cache = Cache::new();
        let mut queue = WorkQueue::new(4, 10, 100, None);
        let item_key = key("one");

        // ACT
        apply_event(
            &Event::Added {
                key: item_key.clone(),
                resource: resource("one", 1),
            },
            &mut cache,
            &mut queue,
            0,
        );
        apply_event(
            &Event::Modified {
                key: item_key.clone(),
                resource: resource("one", 2),
            },
            &mut cache,
            &mut queue,
            0,
        );
        let queued = queue.len();
        apply_event(
            &Event::Deleted {
                key: item_key,
                resource: resource("one", 2),
            },
            &mut cache,
            &mut queue,
            0,
        );

        // ASSERT
        assert_eq!(queued, 1);
        assert!(cache.is_empty());
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn deleted_event_discards_pending_overflow_key() {
        // ARRANGE
        let mut cache = Cache::new();
        let mut queue = WorkQueue::new(1, 10, 100, None);
        let pending_key = key("two");
        apply_event(
            &Event::Added {
                key: key("one"),
                resource: resource("one", 1),
            },
            &mut cache,
            &mut queue,
            0,
        );
        apply_event(
            &Event::Added {
                key: pending_key.clone(),
                resource: resource("two", 1),
            },
            &mut cache,
            &mut queue,
            0,
        );

        // ACT
        apply_event(
            &Event::Deleted {
                key: pending_key,
                resource: resource("two", 1),
            },
            &mut cache,
            &mut queue,
            0,
        );
        let _popped = queue.pop_ready(0).unwrap();
        queue.done(&key("one"), 0);

        // ASSERT
        assert_eq!(queue.pending_len(), 0);
        assert!(queue.is_empty());
    }

    #[test]
    fn find_kind_matches_full_identity() {
        // ARRANGE
        let kinds = vec![kind("Widget"), kind("Gadget")];
        let gadget_key = ResourceKey {
            api_version: "example.test/v1".to_owned(),
            kind: "Gadget".to_owned(),
            name: "g".to_owned(),
        };
        let widget_key = key("w");

        // ACT
        let gadget = find_kind(&kinds, &gadget_key);
        let widget = find_kind(&kinds, &widget_key);

        // ASSERT
        assert_eq!(gadget.unwrap().kind, "Gadget");
        assert_eq!(widget.unwrap().kind, "Widget");
    }
}
