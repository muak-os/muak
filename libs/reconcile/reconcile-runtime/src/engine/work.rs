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

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use reconcile_client::catalog::{Cardinality, ResolvedKind};
    use reconcile_client::wire::identity::ResourceKey;
    use reconcile_client::wire::object::Resource;
    use serde_json::json;

    use super::{apply_event, duration_ms, find_kind};
    use crate::Config;
    use crate::cache::Cache;
    use crate::feed::Event;
    use crate::scheduler::WorkQueue;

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
    fn apply_event_dedups_keys_and_updates_latest_cache() {
        // ARRANGE
        let mut cache = Cache::new();
        let mut queue = WorkQueue::new(
            &Config {
                queue_capacity: 4,
                base_delay_ms: 10,
                max_delay_ms: 100,
                ..Config::default()
            },
            0,
        );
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
        let popped = queue.pop_ready(0);
        apply_event(
            &Event::Modified {
                key: item_key.clone(),
                resource: resource("one", 3),
            },
            &mut cache,
            &mut queue,
            0,
        );

        // ASSERT
        assert_eq!(queue.len(), 1);
        assert_eq!(popped, Some(item_key.clone()));
        assert_eq!(queue.pop_ready(0), None);
        assert_eq!(cache.get(&item_key).unwrap().resource_version(), 3);
    }

    #[test]
    fn apply_event_deleted_removes_cache_and_discards_overflow_key() {
        // ARRANGE
        let mut cache = Cache::new();
        let mut queue = WorkQueue::new(
            &Config {
                queue_capacity: 1,
                base_delay_ms: 10,
                max_delay_ms: 100,
                ..Config::default()
            },
            0,
        );
        let item_key = key("one");
        let pending_key = key("two");
        cache.insert(item_key.clone(), resource("one", 1));
        cache.insert(pending_key.clone(), resource("two", 1));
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
        let pending_after_delete = queue.pending_len();
        let queued_after_delete = queue.len();
        let _popped = queue.pop_ready(0).unwrap();
        queue.done(&item_key);

        // ASSERT
        assert_eq!(pending_after_delete, 0);
        assert_eq!(queued_after_delete, 1);
        assert!(cache.get(&item_key).is_some());
        assert!(queue.is_empty());
    }

    #[test]
    fn apply_event_deleted_removes_cache_without_queueing() {
        // ARRANGE
        let mut cache = Cache::new();
        let mut queue = WorkQueue::new(
            &Config {
                queue_capacity: 4,
                base_delay_ms: 10,
                max_delay_ms: 100,
                ..Config::default()
            },
            0,
        );
        let item_key = key("one");
        cache.insert(item_key.clone(), resource("one", 1));

        // ACT
        apply_event(
            &Event::Deleted {
                key: item_key,
                resource: resource("one", 1),
            },
            &mut cache,
            &mut queue,
            0,
        );
        apply_event(
            &Event::Bookmark {
                resource_version: 9,
            },
            &mut cache,
            &mut queue,
            0,
        );

        // ASSERT
        assert!(cache.get(&key("one")).is_none());
        assert!(queue.is_empty());
        assert_eq!(cache.resource_version(), None);
    }

    #[test]
    fn duration_ms_saturates_and_find_kind_matches_exact_pair() {
        // ARRANGE
        let kinds = vec![kind("Widget"), kind("Gadget")];
        let gadget_key = ResourceKey {
            api_version: "example.test/v1".to_owned(),
            kind: "Gadget".to_owned(),
            name: "g".to_owned(),
        };
        let wrong_version = ResourceKey {
            api_version: "other.test/v1".to_owned(),
            kind: "Gadget".to_owned(),
            name: "g".to_owned(),
        };

        // ACT
        let found = find_kind(&kinds, &gadget_key);
        let widget = find_kind(&kinds, &key("w"));
        let missing = find_kind(&kinds, &wrong_version);
        let saturated = duration_ms(Duration::from_secs(u64::MAX));

        // ASSERT
        assert_eq!(found.unwrap().kind, "Gadget");
        assert_eq!(widget.unwrap().kind, "Widget");
        assert!(missing.is_none());
        assert_eq!(saturated, u64::MAX);
    }
}
