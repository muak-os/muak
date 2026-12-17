//! Watch feed replay, live event, gap and overflow tests.

pub mod common;

#[cfg(test)]
mod tests {
    use reconcile_api::api::{Api, WatchPoll};
    use reconcile_api::errors::ApiError;
    use reconcile_core::meta::ResourceVersion;
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::Precondition;
    use serde_json::{Value, json};

    use super::common::{
        API_VERSION_STR, CODECS, api, apply_body, document, recording_store, registry,
    };

    fn event(poll: WatchPoll) -> Value {
        let WatchPoll::Event(value) = poll else {
            panic!("expected an event, got {poll:?}");
        };

        value
    }

    fn watch_error<T>(result: Result<T, ApiError>) -> ApiError {
        match result {
            Ok(_feed) => panic!("expected a watch error"),
            Err(error) => error,
        }
    }

    fn batch(prefix: &str, count: usize) -> Vec<u8> {
        let documents = (0..count)
            .map(|index| {
                document(
                    API_VERSION_STR,
                    "Test",
                    &format!("{prefix}{index:04}"),
                    json!({ "value": 1_u64 }),
                )
            })
            .collect::<Vec<_>>();

        apply_body(&documents)
    }

    fn resource_field<'a>(event: &'a Value, field: &str) -> &'a Value {
        event
            .get("resource")
            .and_then(|resource| resource.get(field))
            .unwrap()
    }

    #[test]
    fn watch_replays_current_resources_then_bookmark_and_live_events() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[
            document(API_VERSION_STR, "Test", "a", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Test", "b", json!({ "value": 2_u64 })),
        ]))
        .unwrap();

        // ACT
        let mut feed = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::default())
            .unwrap();
        let first = event(feed.poll());
        let second = event(feed.poll());
        let bookmark = event(feed.poll());
        let idle = feed.poll();

        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "c",
            json!({ "value": 3_u64 }),
        )]))
        .unwrap();
        let added = event(feed.poll());
        let after_added = feed.poll();

        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "a",
            json!({ "value": 9_u64 }),
        )]))
        .unwrap();
        let modified = event(feed.poll());
        let last_version = feed.last_version();

        // ASSERT
        assert_eq!(feed.id(), 1_u64);
        assert_eq!(first.get("type"), Some(&json!("added")));
        assert_eq!(resource_field(&first, "name"), &json!("a"));
        assert_eq!(resource_field(&first, "resource_version"), &json!(1_u64));
        assert_eq!(second.get("type"), Some(&json!("added")));
        assert_eq!(resource_field(&second, "name"), &json!("b"));
        assert_eq!(
            bookmark,
            json!({ "type": "bookmark", "resource_version": 2_u64 })
        );
        assert_eq!(idle, WatchPoll::Empty);
        assert_eq!(added.get("type"), Some(&json!("added")));
        assert_eq!(resource_field(&added, "name"), &json!("c"));
        assert_eq!(after_added, WatchPoll::Empty);
        assert_eq!(modified.get("type"), Some(&json!("modified")));
        assert_eq!(resource_field(&modified, "name"), &json!("a"));
        assert_eq!(resource_field(&modified, "generation"), &json!(2_u64));
        assert_eq!(resource_field(&modified, "resource_version"), &json!(4_u64));
        assert_eq!(last_version, ResourceVersion::new(4));
    }

    #[test]
    fn watch_replays_only_events_newer_than_from() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[
            document(API_VERSION_STR, "Test", "a", json!({ "value": 1_u64 })),
            document(API_VERSION_STR, "Test", "b", json!({ "value": 2_u64 })),
            document(API_VERSION_STR, "Test", "c", json!({ "value": 3_u64 })),
        ]))
        .unwrap();

        // ACT
        let mut feed = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::new(1))
            .unwrap();
        let first = event(feed.poll());
        let second = event(feed.poll());
        let bookmark = event(feed.poll());
        let idle = feed.poll();

        // ASSERT
        assert_eq!(resource_field(&first, "name"), &json!("b"));
        assert_eq!(resource_field(&second, "name"), &json!("c"));
        assert_eq!(
            bookmark,
            json!({ "type": "bookmark", "resource_version": 3_u64 })
        );
        assert_eq!(idle, WatchPoll::Empty);
    }

    #[test]
    fn watch_of_a_kind_without_history_starts_with_a_bookmark() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Pair",
            "pair",
            json!({ "value": 2_u64 }),
        )]))
        .unwrap();

        // ACT
        let mut feed = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::new(1))
            .unwrap();
        let bookmark = event(feed.poll());
        let idle = feed.poll();

        // ASSERT
        assert_eq!(
            bookmark,
            json!({ "type": "bookmark", "resource_version": 1_u64 })
        );
        assert_eq!(idle, WatchPoll::Empty);
    }

    #[test]
    fn watch_from_a_future_version_is_gone() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "a",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();

        // ACT
        let error = watch_error(api.watch(API_VERSION_STR, "tests", ResourceVersion::new(5)));

        // ASSERT
        assert_eq!(error, ApiError::Gone);
    }

    #[test]
    fn watch_from_a_version_older_than_retained_history_is_gone() {
        // ARRANGE
        let api = api();
        api.apply(&batch("r", 1030)).unwrap();

        // ACT
        let error = watch_error(api.watch(API_VERSION_STR, "tests", ResourceVersion::new(1)));

        // ASSERT
        assert_eq!(error, ApiError::Gone);
    }

    #[test]
    fn watch_rejects_unknown_paths() {
        // ARRANGE
        let api = api();

        // ACT
        let unknown_plural =
            watch_error(api.watch(API_VERSION_STR, "ghosts", ResourceVersion::default()));
        let wrong_version =
            watch_error(api.watch("muak.dev/v2", "tests", ResourceVersion::default()));

        // ASSERT
        assert_eq!(unknown_plural, ApiError::NotFound);
        assert_eq!(wrong_version, ApiError::NotFound);
    }

    #[test]
    fn watch_overflow_emits_resync_and_ends_the_feed() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "seed",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        let mut feed = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::new(1))
            .unwrap();
        let bookmark = event(feed.poll());

        // ACT
        api.apply(&batch("x", 1030)).unwrap();
        let resync = event(feed.poll());
        let first_end = feed.poll();
        let second_end = feed.poll();
        let last_version = feed.last_version();

        // ASSERT
        assert_eq!(
            bookmark,
            json!({ "type": "bookmark", "resource_version": 1_u64 })
        );
        assert_eq!(resync, json!({ "type": "resync" }));
        assert_eq!(first_end, WatchPoll::Ended);
        assert_eq!(second_end, WatchPoll::Ended);
        assert_eq!(last_version, ResourceVersion::new(1));
    }

    #[test]
    fn dropping_a_feed_unsubscribes_without_blocking_later_writes() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "seed",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        let feed = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::new(1))
            .unwrap();
        let id = feed.id();

        // ACT
        drop(feed);
        let applied = api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "next",
            json!({ "value": 2_u64 }),
        )]));
        let mut reopened = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::default())
            .unwrap();
        let first = event(reopened.poll());

        // ASSERT
        assert!(id > 0_u64);
        let applied = applied.unwrap();
        assert_eq!(applied.get("resource_version"), Some(&json!(2_u64)));
        assert_eq!(first.get("type"), Some(&json!("added")));
        assert_eq!(resource_field(&first, "name"), &json!("next"));
    }

    #[test]
    fn dropping_a_feed_records_unsubscribe_on_the_store() {
        // ARRANGE
        let (store, unsubscribed) = recording_store();
        let api = Api::new(registry(), &CODECS, store);
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "seed",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        let feed = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::new(1))
            .unwrap();
        let id = feed.id();

        // ACT
        drop(feed);
        let recorded = unsubscribed.lock().unwrap().clone();

        // ASSERT
        assert_eq!(recorded, vec![id]);
    }

    #[test]
    fn watch_emits_a_deleted_event_for_a_deleted_resource() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();
        let mut feed = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::new(1))
            .unwrap();
        let bookmark = event(feed.poll());

        // ACT
        api.delete(API_VERSION_STR, "tests", "first", Precondition::default())
            .unwrap();
        let deleted = event(feed.poll());

        // ASSERT
        assert_eq!(
            bookmark,
            json!({ "type": "bookmark", "resource_version": 1_u64 })
        );
        assert_eq!(deleted.get("type"), Some(&json!("deleted")));
        assert_eq!(resource_field(&deleted, "name"), &json!("first"));
        assert_eq!(resource_field(&deleted, "resource_version"), &json!(2_u64));
    }

    #[test]
    fn watch_feed_last_version_starts_at_from() {
        // ARRANGE
        let api = api();
        api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "a",
            json!({ "value": 1_u64 }),
        )]))
        .unwrap();

        // ACT
        let mut feed = api
            .watch(API_VERSION_STR, "tests", ResourceVersion::default())
            .unwrap();
        let initial = feed.last_version();
        let _added = event(feed.poll());
        let after_added = feed.last_version();
        let _bookmark = event(feed.poll());
        let after_bookmark = feed.last_version();

        // ASSERT
        assert_eq!(initial, ResourceVersion::default());
        assert_eq!(after_added, ResourceVersion::new(1));
        assert_eq!(after_bookmark, ResourceVersion::new(1));
    }

    #[test]
    fn service_api_works_with_an_explicit_memory_store_handle() {
        // ARRANGE
        let store = super::common::store();
        let api: Api<MemoryStore> = Api::new(registry(), &CODECS, store);

        // ACT
        let applied = api.apply(&apply_body(&[document(
            API_VERSION_STR,
            "Test",
            "first",
            json!({ "value": 1_u64 }),
        )]));

        // ASSERT
        assert_eq!(
            applied.unwrap().get("resource_version"),
            Some(&json!(1_u64))
        );
    }
}
