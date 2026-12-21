#[cfg(test)]
mod tests {
    use reconcile_core::SNAPSHOT_API_VERSION;
    use reconcile_core::meta::{ResourceVersion, Timestamp, Uid};
    use reconcile_store::events::WatchEvent;
    use reconcile_store::failure::{PersistError, StoreError};
    use reconcile_store::store::Store;
    use serde_json::{Value, json};

    use crate::common::{
        LINK_API, LINK_KIND, PLAIN_API, apply_now, condition, document, drain_feed, entry_value,
        finalizers_now, ghost_raw_entry, link_doc, link_doc_spec, link_entry_json,
        link_only_registry, link_spec, link_spec_mtu, link_spec_up, link_target, meta, name,
        new_store, plain_doc, plain_entry_json, plain_raw_entry, precondition, registry,
        snapshot_value, status_conditions, status_now, status_ready,
    };

    fn invalid_snapshot_parts(error: StoreError) -> (String, String) {
        let StoreError::InvalidSnapshot { context, message } = error else {
            panic!("expected invalid snapshot error, got {error:?}");
        };

        (context, message)
    }

    fn entry_named<'a>(snapshot: &'a Value, resource_name: &str) -> &'a Value {
        snapshot["resource"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"].as_str() == Some(resource_name))
            .unwrap()
    }

    #[test]
    fn round_trips_entries_metadata_and_counters() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let link_name = name("link0");
        status_now(
            &mut store,
            link_target(&link_name),
            precondition(None, None),
            1,
            &status_ready(true),
            20,
        )
        .unwrap();
        finalizers_now(
            &mut store,
            link_target(&link_name),
            precondition(None, None),
            vec![String::from("reconcile.dev/link")],
            30,
        )
        .unwrap();
        apply_now(&mut store, &[plain_doc("plain0")], 40).unwrap();
        let original = store.snapshot();

        // ACT
        let restored = Store::restore(registry(), &original).unwrap();

        // ASSERT
        assert_eq!(SNAPSHOT_API_VERSION, "reconcile.dev/v1");
        assert_eq!(original["api_version"].as_str(), Some(SNAPSHOT_API_VERSION));
        assert_eq!(original["resource_version"].as_u64(), Some(4));
        assert_eq!(original["next_uid"].as_u64(), Some(3));
        let entries = original["resource"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["api_version"].as_str(), Some(PLAIN_API));
        assert_eq!(entries[0]["kind"].as_str(), Some("Plain"));
        assert_eq!(entries[0]["name"].as_str(), Some("plain0"));
        assert_eq!(entries[0]["uid"].as_u64(), Some(2));
        assert_eq!(entries[0]["spec"], json!({"value": "unset"}));
        assert!(entries[0].get("status").is_none());
        assert!(entries[0].get("deletion_timestamp").is_none());
        assert_eq!(entries[1]["api_version"].as_str(), Some(LINK_API));
        assert_eq!(entries[1]["kind"].as_str(), Some(LINK_KIND));
        assert_eq!(entries[1]["name"].as_str(), Some("link0"));
        assert_eq!(entries[1]["uid"].as_u64(), Some(1));
        assert_eq!(entries[1]["generation"].as_u64(), Some(1));
        assert_eq!(entries[1]["observed_generation"].as_u64(), Some(1));
        assert_eq!(entries[1]["resource_version"].as_u64(), Some(3));
        assert_eq!(entries[1]["created_at"].as_u64(), Some(10));
        assert_eq!(entries[1]["updated_at"].as_u64(), Some(30));
        assert_eq!(entries[1]["finalizers"], json!(["reconcile.dev/link"]));
        assert_eq!(entries[1]["status"], json!({"ready": true}));
        assert_eq!(entries[1]["spec"], json!({"type": "dummy", "up": false}));
        assert!(entries[1].get("deletion_timestamp").is_none());
        assert_eq!(restored.snapshot(), original);
        assert_eq!(
            restored
                .get(LINK_API, "links", &link_name)
                .unwrap()
                .resource
                .meta
                .uid,
            Uid::new(1)
        );
    }

    #[test]
    fn round_trips_nested_conditions_in_snapshot() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let link_name = name("link0");
        let status =
            status_conditions(&[condition("Ready", "True"), condition("Observed", "Unknown")]);
        status_now(
            &mut store,
            link_target(&link_name),
            precondition(None, None),
            1,
            &status,
            20,
        )
        .unwrap();
        let original = store.snapshot();

        // ACT
        let restored = Store::restore(registry(), &original).unwrap();

        // ASSERT
        let entry = entry_named(&original, "link0");
        assert_eq!(entry["status"], status);
        assert_eq!(restored.snapshot(), original);
        assert_eq!(
            restored
                .get(LINK_API, "links", &link_name)
                .unwrap()
                .resource
                .status,
            Some(status)
        );
    }

    #[test]
    fn restored_store_continues_counters_and_generations() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        apply_now(&mut store, &[plain_doc("plain0")], 20).unwrap();
        let original = store.snapshot();
        let mut restored = Store::restore(registry(), &original).unwrap();
        let plain_change = document(PLAIN_API, "Plain", "plain0", json!({"value": "changed"}));

        // ACT
        let result = apply_now(&mut restored, &[plain_change], 50).unwrap();

        // ASSERT
        assert_eq!(result.resource_version, ResourceVersion::new(3));
        let plain = restored.get(PLAIN_API, "plains", &name("plain0")).unwrap();
        assert_eq!(plain.resource.meta.uid, Uid::new(2));
        assert_eq!(plain.resource.meta.generation.get(), 2);
        assert_eq!(
            plain.resource.meta.resource_version,
            ResourceVersion::new(3)
        );
    }

    #[test]
    fn restore_empty_snapshot_preserves_counters_and_history_floor() {
        // ARRANGE
        let data = snapshot_value(10, 7, Vec::new());
        let mut store = Store::restore(registry(), &data).unwrap();

        // ACT
        let mut from_zero = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        let zero_events = drain_feed(&mut from_zero);
        let from_old = store.watch(LINK_API, "links", ResourceVersion::new(9));
        let from_current = store.watch(LINK_API, "links", ResourceVersion::new(10));
        let mut current = from_current.unwrap();
        let current_events = drain_feed(&mut current);
        let applied = apply_now(&mut store, &[link_doc("link0")], 20).unwrap();

        // ASSERT
        assert_eq!(store.resource_version(), ResourceVersion::new(11));
        assert_eq!(store.snapshot()["next_uid"].as_u64(), Some(8));
        assert_eq!(
            zero_events,
            vec![WatchEvent::Bookmark(ResourceVersion::new(10))]
        );
        assert_eq!(from_old.err(), Some(StoreError::Gone));
        assert_eq!(
            current_events,
            vec![WatchEvent::Bookmark(ResourceVersion::new(10))]
        );
        assert_eq!(applied.resource_version, ResourceVersion::new(11));
        assert_eq!(
            store
                .get(LINK_API, "links", &name("link0"))
                .unwrap()
                .resource
                .meta
                .uid,
            Uid::new(7)
        );
    }

    #[test]
    fn restore_makes_history_unavailable_before_restored_version() {
        // ARRANGE
        let entry = link_entry_json("link0", link_spec_up(false), Some(json!({})));
        let data = snapshot_value(5, 2, vec![entry]);
        let mut store = Store::restore(registry(), &data).unwrap();

        // ACT
        let old = store.watch(LINK_API, "links", ResourceVersion::new(4));
        let current = store.watch(LINK_API, "links", ResourceVersion::new(5));
        let mut current_feed = current.unwrap();
        let current_events = drain_feed(&mut current_feed);
        let changed = apply_now(
            &mut store,
            &[link_doc_spec("link0", link_spec_up(true))],
            30,
        )
        .unwrap();
        let replay = store.watch(LINK_API, "links", ResourceVersion::new(5));

        // ASSERT
        assert_eq!(old.err(), Some(StoreError::Gone));
        assert_eq!(
            current_events,
            vec![WatchEvent::Bookmark(ResourceVersion::new(5))]
        );
        assert_eq!(changed.resource_version, ResourceVersion::new(6));
        let mut replay_feed = replay.unwrap();
        let events = drain_feed(&mut replay_feed);
        assert_eq!(events.len(), 2);
        let WatchEvent::Modified(ref event) = events[0] else {
            panic!("expected modified event");
        };
        assert_eq!(event.meta().resource_version, ResourceVersion::new(6));
        assert_eq!(event.meta().generation.get(), 2);
        assert_eq!(events[1], WatchEvent::Bookmark(ResourceVersion::new(6)));
    }

    #[test]
    fn restore_applies_schema_defaults_to_known_entries() {
        // ARRANGE
        let entry = link_entry_json("link0", link_spec(), Some(json!({})));
        let data = snapshot_value(1, 2, vec![entry]);

        // ACT
        let restored = Store::restore(registry(), &data).unwrap();

        // ASSERT
        let view = restored.get(LINK_API, "links", &name("link0")).unwrap();
        assert_eq!(view.resource.spec, json!({"type": "dummy", "up": false}));
    }

    #[test]
    fn rejects_invalid_known_entries_in_snapshot() {
        // ARRANGE
        let cases = vec![
            (
                link_entry_json("link0", link_spec_mtu(100), Some(json!({}))),
                String::from("mtu: out of range"),
            ),
            (
                link_entry_json("link0", link_spec_up(false), Some(json!({"ready": "yes"}))),
                String::from("ready: expected a boolean"),
            ),
            (
                link_entry_json("abcdefghijklmnop", link_spec_up(false), Some(json!({}))),
                String::from("name: too long"),
            ),
        ];

        // ACT
        let mut failures = Vec::new();
        for (entry, expected) in cases {
            let data = snapshot_value(1, 2, vec![entry]);
            let error = Store::restore(registry(), &data).err().unwrap();
            failures.push((error, expected));
        }

        // ASSERT
        for (error, expected) in failures {
            let (context, message) = invalid_snapshot_parts(error);
            assert!(context.contains(LINK_API));
            assert!(context.contains(LINK_KIND));
            assert!(message.contains(expected.as_str()));
        }
    }

    #[test]
    fn rejects_missing_or_unexpected_status_in_snapshot() {
        // ARRANGE
        let missing = snapshot_value(
            1,
            2,
            vec![link_entry_json("link0", link_spec_up(false), None)],
        );
        let unexpected = snapshot_value(1, 3, vec![plain_entry_json("plain0", Some(json!({})))]);

        // ACT
        let missing_error = Store::restore(registry(), &missing).err().unwrap();
        let unexpected_error = Store::restore(registry(), &unexpected).err().unwrap();

        // ASSERT
        assert!(matches!(
            missing_error,
            StoreError::InvalidSnapshot { ref message, .. } if message == "missing status"
        ));
        assert!(matches!(
            unexpected_error,
            StoreError::InvalidSnapshot { ref message, .. } if message == "unexpected status"
        ));
    }

    #[test]
    fn rejects_duplicate_snapshot_entries() {
        // ARRANGE
        let first = link_entry_json("link0", link_spec_up(false), Some(json!({})));
        let second = entry_value(
            LINK_API,
            LINK_KIND,
            "link0",
            &meta(2, 1),
            link_spec_up(false),
            Some(json!({})),
        );
        let data = snapshot_value(1, 3, vec![first, second]);

        // ACT
        let error = Store::restore(registry(), &data).err().unwrap();

        // ASSERT
        assert!(matches!(
            error,
            StoreError::InvalidSnapshot { ref message, .. } if message == "duplicate resource"
        ));
    }

    #[test]
    fn rejects_invalid_metadata_invariants() {
        // ARRANGE
        let base = link_entry_json("link0", link_spec_up(false), Some(json!({})));
        let mut observed_ahead = base.clone();
        observed_ahead["observed_generation"] = json!(2_u64);
        let mut generation_zero = base.clone();
        generation_zero["generation"] = json!(0_u64);
        let mut duplicate_finalizer = base.clone();
        duplicate_finalizer["finalizers"] = json!(["a", "a"]);
        let mut empty_finalizer = base.clone();
        empty_finalizer["finalizers"] = json!(["a", ""]);
        let mut too_many_finalizers = base.clone();
        too_many_finalizers["finalizers"] = json!(["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        let mut deletion_without_finalizers = base.clone();
        deletion_without_finalizers["deletion_timestamp"] = json!(90_u64);
        let mut resource_version_ahead = base.clone();
        resource_version_ahead["resource_version"] = json!(2_u64);
        let duplicate_uid = entry_value(
            LINK_API,
            LINK_KIND,
            "link1",
            &meta(1, 1),
            link_spec_up(false),
            Some(json!({})),
        );
        let cases = vec![
            (
                snapshot_value(1, 2, vec![observed_ahead]),
                String::from("observed_generation"),
            ),
            (
                snapshot_value(1, 2, vec![generation_zero]),
                String::from("generation"),
            ),
            (
                snapshot_value(1, 2, vec![duplicate_finalizer]),
                String::from("duplicate"),
            ),
            (
                snapshot_value(1, 2, vec![empty_finalizer]),
                String::from("non-empty"),
            ),
            (
                snapshot_value(1, 2, vec![too_many_finalizers]),
                String::from("more than 8"),
            ),
            (
                snapshot_value(1, 2, vec![deletion_without_finalizers]),
                String::from("deletion_timestamp"),
            ),
            (
                snapshot_value(1, 2, vec![resource_version_ahead]),
                String::from("resource_version exceeds snapshot"),
            ),
            (
                snapshot_value(1, 3, vec![base.clone(), duplicate_uid]),
                String::from("duplicate uid"),
            ),
            (snapshot_value(1, 1, vec![base]), String::from("next_uid")),
        ];

        // ACT
        let results: Vec<(Result<Store, StoreError>, String)> = cases
            .into_iter()
            .map(|(data, expected)| (Store::restore(registry(), &data), expected))
            .collect();

        // ASSERT
        for (result, expected) in results {
            let error = result.err().unwrap();
            let (context, message) = invalid_snapshot_parts(error);
            assert_ne!(context, "");
            assert!(
                message.contains(expected.as_str()),
                "expected `{expected}` in `{message}`"
            );
        }
    }

    #[test]
    fn rejects_missing_or_invalid_identity_and_name() {
        // ARRANGE
        let base = link_entry_json("link0", link_spec_up(false), Some(json!({})));
        let mut missing_api = base.clone();
        missing_api.as_object_mut().unwrap().remove("api_version");
        let mut missing_kind = base.clone();
        missing_kind.as_object_mut().unwrap().remove("kind");
        let mut missing_name = base.clone();
        missing_name.as_object_mut().unwrap().remove("name");
        let mut empty_name = base.clone();
        empty_name["name"] = json!("");
        let mut long_name = base.clone();
        long_name["name"] = Value::String("a".repeat(64));
        let mut empty_api = base.clone();
        empty_api["api_version"] = json!("");
        let mut empty_kind = base;
        empty_kind["kind"] = json!("");
        let cases = vec![
            (missing_api, "missing field `api_version`"),
            (missing_kind, "missing field `kind`"),
            (missing_name, "missing field `name`"),
            (empty_name, "name is empty"),
            (long_name, "name is too long"),
            (empty_api, "non-empty string"),
            (empty_kind, "non-empty string"),
        ];

        // ACT
        let results: Vec<(StoreError, &str)> = cases
            .into_iter()
            .map(|(entry, expected)| {
                let data = snapshot_value(1, 2, vec![entry]);
                (Store::restore(registry(), &data).err().unwrap(), expected)
            })
            .collect();

        // ASSERT
        for (error, expected) in results {
            let (context, message) = invalid_snapshot_parts(error);
            assert!(context.starts_with("resource[0]") || context.contains(LINK_API));
            assert!(
                message.contains(expected),
                "expected `{expected}` in `{message}`"
            );
        }
    }

    #[test]
    fn preserves_unregistered_raw_entries_and_promotes_when_registered() {
        // ARRANGE
        let link = link_entry_json("link0", link_spec_up(false), Some(json!({})));
        let ghost = ghost_raw_entry();
        let plain_raw = plain_raw_entry("rawplain");
        let data = snapshot_value(2, 11, vec![link, ghost.clone(), plain_raw.clone()]);
        let mut store = Store::restore(link_only_registry(), &data).unwrap();
        let initial = store.snapshot();
        let mut persisted = Vec::new();
        let mut persist = |next: &Value| -> Result<(), PersistError> {
            persisted = next["resource"].as_array().unwrap().clone();
            Ok(())
        };

        // ACT
        let result = store
            .apply(&[link_doc("link1")], Timestamp::new(20), &mut persist)
            .unwrap();
        let preserved = store.snapshot();
        let promoted = Store::restore(registry(), &preserved).unwrap();

        // ASSERT
        assert_eq!(entry_named(&initial, "ghost0"), &ghost);
        assert_eq!(entry_named(&initial, "rawplain"), &plain_raw);
        assert_eq!(result.resource_version, ResourceVersion::new(3));
        assert_eq!(
            persisted.as_slice(),
            preserved["resource"].as_array().unwrap().as_slice()
        );
        assert_eq!(entry_named(&preserved, "ghost0"), &ghost);
        assert_eq!(entry_named(&preserved, "rawplain"), &plain_raw);
        assert_eq!(promoted.snapshot()["resource"].as_array().unwrap().len(), 4);
        assert_eq!(entry_named(&promoted.snapshot(), "ghost0"), &ghost);
        let rawplain = promoted
            .get(PLAIN_API, "plains", &name("rawplain"))
            .unwrap();
        assert_eq!(rawplain.resource.meta.uid, Uid::new(10));
        assert_eq!(rawplain.resource.status, None);
        assert_eq!(rawplain.resource.spec, json!({"value": "unset"}));
    }

    #[test]
    fn persistence_failure_keeps_unregistered_entries_and_state() {
        // ARRANGE
        let entry = link_entry_json("link0", link_spec_up(false), Some(json!({})));
        let ghost = ghost_raw_entry();
        let data = snapshot_value(2, 10, vec![entry, ghost.clone()]);
        let mut store = Store::restore(registry(), &data).unwrap();
        let before = store.snapshot();
        let mut persist = |next: &Value| -> Result<(), PersistError> {
            assert_eq!(entry_named(next, "ghost0"), &ghost);
            Err(PersistError::new("disk full"))
        };

        // ACT
        let error = store
            .apply(&[link_doc("link1")], Timestamp::new(20), &mut persist)
            .unwrap_err();

        // ASSERT
        assert_eq!(
            error,
            StoreError::Persistence(PersistError::new("disk full"))
        );
        assert_eq!(store.snapshot(), before);
        assert_eq!(store.resource_version(), ResourceVersion::new(2));
        assert_eq!(
            store.get(LINK_API, "links", &name("link1")).unwrap_err(),
            StoreError::NotFound
        );
    }

    #[test]
    fn preserves_unknown_kind_snapshot_entries_as_raw() {
        // ARRANGE
        let entry = json!({
            "api_version": "ghost.reconcile.dev/v1",
            "kind": "Ghost",
            "name": "ghost0",
            "uid": 9_u64,
            "generation": 1_u64,
            "resource_version": 1_u64,
            "observed_generation": 0_u64,
            "finalizers": [],
            "created_at": 100_u64,
            "updated_at": 100_u64,
            "spec": {"nested": {"value": [1_i64, 2_i64]}}
        });
        let data = snapshot_value(1, 10, vec![entry.clone()]);

        // ACT
        let restored = Store::restore(registry(), &data).unwrap();

        // ASSERT
        assert_eq!(restored.snapshot(), data);
        assert_eq!(restored.snapshot()["resource"], json!([entry]));
    }

    #[test]
    fn round_trips_deletion_timestamp_and_rejects_unknown_raw_entry_fields() {
        // ARRANGE
        let mut meta = meta(1, 1);
        meta.deletion_timestamp = Some(Timestamp::new(90));
        meta.finalizers = vec![String::from("reconcile.dev/link")];
        let entry = entry_value(
            LINK_API,
            LINK_KIND,
            "link0",
            &meta,
            link_spec_up(false),
            Some(json!({})),
        );
        let mut raw = plain_raw_entry("rawplain");
        raw.as_object_mut()
            .unwrap()
            .insert(String::from("unexpected"), Value::Bool(true));
        let valid = snapshot_value(1, 2, vec![entry]);
        let invalid = snapshot_value(1, 11, vec![raw]);

        // ACT
        let restored = Store::restore(registry(), &valid).unwrap();
        let error = Store::restore(registry(), &invalid).err().unwrap();

        // ASSERT
        assert_eq!(restored.snapshot(), valid);
        assert_eq!(
            restored
                .get(LINK_API, "links", &name("link0"))
                .unwrap()
                .resource
                .meta
                .deletion_timestamp,
            Some(Timestamp::new(90))
        );
        let (context, message) = invalid_snapshot_parts(error);
        assert!(context.contains(PLAIN_API));
        assert!(message.contains("unknown field `unexpected`"));
    }

    #[test]
    fn rejects_malformed_raw_entry_entries() {
        // ARRANGE
        let not_object = snapshot_value(1, 2, vec![json!("oops")]);
        let missing_kind =
            snapshot_value(1, 2, vec![json!({"api_version": "ghost.reconcile.dev/v1"})]);
        let bad_status = snapshot_value(
            1,
            2,
            vec![json!({
                "api_version": "ghost.reconcile.dev/v1",
                "kind": "Ghost",
                "name": "ghost0",
                "uid": 9_u64,
                "generation": 1_u64,
                "resource_version": 1_u64,
                "observed_generation": 0_u64,
                "finalizers": [],
                "created_at": 100_u64,
                "updated_at": 100_u64,
                "spec": {},
                "status": "bad"
            })],
        );
        let bad_spec = snapshot_value(
            1,
            2,
            vec![json!({
                "api_version": "ghost.reconcile.dev/v1",
                "kind": "Ghost",
                "name": "ghost0",
                "uid": 9_u64,
                "generation": 1_u64,
                "resource_version": 1_u64,
                "observed_generation": 0_u64,
                "finalizers": [],
                "created_at": 100_u64,
                "updated_at": 100_u64,
                "spec": "bad"
            })],
        );

        // ACT
        let first = Store::restore(registry(), &not_object).err().unwrap();
        let second = Store::restore(registry(), &missing_kind).err().unwrap();
        let third = Store::restore(registry(), &bad_status).err().unwrap();
        let fourth = Store::restore(registry(), &bad_spec).err().unwrap();

        // ASSERT
        assert!(matches!(
            first,
            StoreError::InvalidSnapshot { ref context, ref message }
                if context == "resource[0]" && message == "expected an object"
        ));
        assert!(matches!(
            second,
            StoreError::InvalidSnapshot { ref context, ref message }
                if context == "resource[0]" && message == "missing field `kind`"
        ));
        assert!(matches!(
            third,
            StoreError::InvalidSnapshot { ref context, ref message }
                if context == "ghost.reconcile.dev/v1/Ghost ghost0"
                    && message == "field `status` must be an object"
        ));
        assert!(matches!(
            fourth,
            StoreError::InvalidSnapshot { ref context, ref message }
                if context == "ghost.reconcile.dev/v1/Ghost ghost0"
                    && message == "field `spec` must be an object"
        ));
    }

    #[test]
    fn rejects_unregistered_entries_violating_snapshot_invariants() {
        // ARRANGE
        let mut ahead = ghost_raw_entry();
        ahead["resource_version"] = json!(4_u64);
        let version_data = snapshot_value(3, 11, vec![ahead]);

        let raw_uid = ghost_raw_entry();
        let counter_data = snapshot_value(1, 9, vec![raw_uid]);

        let first = ghost_raw_entry();
        let mut second = ghost_raw_entry();
        second["uid"] = json!(10_u64);
        let duplicate_data = snapshot_value(1, 11, vec![first, second]);

        // ACT
        let version_error = Store::restore(registry(), &version_data).err().unwrap();
        let counter_error = Store::restore(registry(), &counter_data).err().unwrap();
        let duplicate_error = Store::restore(registry(), &duplicate_data).err().unwrap();

        // ASSERT
        let (version_context, version_message) = invalid_snapshot_parts(version_error);
        assert_eq!(version_context, "ghost.reconcile.dev/v1/Ghost ghost0");
        assert_eq!(
            version_message,
            "resource_version exceeds snapshot resource_version"
        );
        let (counter_context, counter_message) = invalid_snapshot_parts(counter_error);
        assert_eq!(counter_context, "snapshot");
        assert_eq!(
            counter_message,
            "next_uid must be greater than the maximum uid"
        );
        let (duplicate_context, duplicate_message) = invalid_snapshot_parts(duplicate_error);
        assert_eq!(duplicate_context, "ghost.reconcile.dev/v1/Ghost ghost0");
        assert_eq!(duplicate_message, "duplicate resource");
    }

    #[test]
    fn rejects_invalid_snapshot_document_fields() {
        // ARRANGE
        let invalid_api = json!({
            "api_version": "other/v1",
            "resource_version": 0_u64,
            "next_uid": 1_u64,
            "resource": []
        });
        let unknown_field = json!({
            "api_version": "reconcile.dev/v1",
            "resource_version": 0_u64,
            "next_uid": 1_u64,
            "resource": [],
            "extra": true
        });
        let wrong_resource_type = json!({
            "api_version": "reconcile.dev/v1",
            "resource_version": 0_u64,
            "next_uid": 1_u64,
            "resource": {}
        });
        let missing_counter = json!({
            "api_version": "reconcile.dev/v1",
            "resource": []
        });

        // ACT
        let cases = [
            Store::restore(registry(), &invalid_api).err().unwrap(),
            Store::restore(registry(), &unknown_field).err().unwrap(),
            Store::restore(registry(), &wrong_resource_type)
                .err()
                .unwrap(),
            Store::restore(registry(), &missing_counter).err().unwrap(),
        ];

        // ASSERT
        let messages: Vec<(String, String)> =
            cases.into_iter().map(invalid_snapshot_parts).collect();
        assert_eq!(messages[0].0, "snapshot");
        assert!(messages[0].1.contains("api_version"));
        assert!(messages[1].1.contains("unknown field `extra`"));
        assert!(messages[2].1.contains("field `resource` must be an array"));
        assert!(messages[3].1.contains("missing field `resource_version`"));
    }

    #[test]
    fn rejects_missing_entry_fields() {
        // ARRANGE
        let base = link_entry_json("link0", link_spec_up(false), Some(json!({})));
        let cases = vec![
            ("uid", "missing field `uid`"),
            ("finalizers", "missing field `finalizers`"),
            ("spec", "missing field `spec`"),
            ("created_at", "missing field `created_at`"),
        ];

        // ACT
        let results: Vec<(StoreError, &str)> = cases
            .into_iter()
            .map(|(field, expected)| {
                let mut entry = base.clone();
                entry.as_object_mut().unwrap().remove(field);
                let data = snapshot_value(1, 2, vec![entry]);
                (Store::restore(registry(), &data).err().unwrap(), expected)
            })
            .collect();

        // ASSERT
        for (error, expected) in results {
            let (context, message) = invalid_snapshot_parts(error);
            assert!(context.contains(LINK_API));
            assert_eq!(message, expected);
        }
    }

    #[test]
    fn rejects_malformed_entry_field_types_and_ranges() {
        // ARRANGE
        let base = link_entry_json("link0", link_spec_up(false), Some(json!({})));
        let mut inputs = Vec::new();
        for (field, value) in [
            ("uid", json!(-1_i64)),
            ("resource_version", json!(-1_i64)),
            ("resource_version", json!(1.5_f64)),
            ("deletion_timestamp", json!(-5_i64)),
            ("deletion_timestamp", Value::Null),
            ("finalizers", json!([1_i64])),
            ("api_version", json!(5_u64)),
        ] {
            let mut entry = base.clone();
            entry[field] = value;
            inputs.push(snapshot_value(1, 2, vec![entry]));
        }
        let expected = [
            "field `uid` must be an unsigned integer",
            "field `resource_version` must be an unsigned integer",
            "field `resource_version` must be an unsigned integer",
            "field `deletion_timestamp` must be an unsigned integer",
            "field `deletion_timestamp` must be an unsigned integer",
            "field `finalizers[0]` must be a string",
            "field `api_version` must be a string",
        ];

        // ACT
        let results: Vec<(String, String)> = inputs
            .into_iter()
            .map(|data| invalid_snapshot_parts(Store::restore(registry(), &data).err().unwrap()))
            .collect();

        // ASSERT
        for ((_, message), expected) in results.into_iter().zip(expected) {
            assert_eq!(message.as_str(), expected);
        }
    }

    #[test]
    fn rejects_malformed_snapshot_counter_fields() {
        // ARRANGE
        let cases = vec![
            (
                json!({"api_version": 5_u64, "resource_version": 0_u64, "next_uid": 1_u64}),
                "field `api_version` must be a string",
            ),
            (
                json!({"api_version": "reconcile.dev/v1", "resource_version": -1_i64, "next_uid": 1_u64}),
                "field `resource_version` must be an unsigned integer",
            ),
            (
                json!({"api_version": "reconcile.dev/v1", "resource_version": 1.5_f64, "next_uid": 1_u64}),
                "field `resource_version` must be an unsigned integer",
            ),
            (
                json!({"api_version": "reconcile.dev/v1", "resource_version": 0_u64}),
                "missing field `next_uid`",
            ),
        ];

        // ACT
        let results: Vec<(String, String)> = cases
            .into_iter()
            .map(|(data, expected)| {
                let error = Store::restore(registry(), &data).err().unwrap();
                let (_, message) = invalid_snapshot_parts(error);
                (message, String::from(expected))
            })
            .collect();

        // ASSERT
        for (message, expected) in results {
            assert_eq!(message, expected);
        }
    }

    #[test]
    fn restore_accepts_metadata_boundaries() {
        // ARRANGE
        let link_name = "b".repeat(15);
        let mut link = link_entry_json(&link_name, link_spec_up(false), Some(json!({})));
        link["observed_generation"] = json!(1_u64);
        link["finalizers"] = json!(["a", "b", "c", "d", "e", "f", "g", "h"]);
        let mut ghost = ghost_raw_entry();
        ghost["name"] = json!("a".repeat(63));
        let data = snapshot_value(1, 10, vec![ghost, link]);

        // ACT
        let restored = Store::restore(registry(), &data).unwrap();

        // ASSERT
        assert_eq!(restored.snapshot(), data);
        let stored = restored.get(LINK_API, "links", &name(&link_name)).unwrap();
        assert_eq!(stored.resource.meta.finalizers.len(), 8);
        assert_eq!(stored.resource.meta.observed_generation.get(), 1);
    }
}
