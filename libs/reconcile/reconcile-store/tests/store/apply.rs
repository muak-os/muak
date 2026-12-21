#[cfg(test)]
mod tests {
    use reconcile_core::meta::{ResourceVersion, Timestamp, Uid};
    use reconcile_core::name::Name;
    use reconcile_store::events::WatchEvent;
    use reconcile_store::failure::{PersistError, StoreError};
    use reconcile_store::types::{ApplyError, ApplyInput};
    use serde_json::{Value, json};

    use crate::common::{
        LINK_API, LINK_KIND, apply_now, delete_now, document, drain_feed, finalizers_now,
        invalid_pairs, link_doc, link_doc_spec, link_spec, link_spec_up, link_target, new_store,
        noop, plain_doc, precondition, status_now, status_ready,
    };

    #[test]
    fn creates_new_resource_with_counters_defaults_and_status() {
        // ARRANGE
        let mut store = new_store();
        let documents = [link_doc("link0")];

        // ACT
        let result = apply_now(&mut store, &documents, 10).unwrap();

        // ASSERT
        let key = &result.created[0];
        assert_eq!(key.api_version, LINK_API);
        assert_eq!(key.kind, LINK_KIND);
        assert_eq!(key.name.as_str(), "link0");
        assert_eq!(result.updated, Vec::new());
        assert_eq!(result.resource_version, ResourceVersion::new(1));
        let view = store.get(LINK_API, "links", &key.name).unwrap();
        let meta = &view.resource.meta;
        assert_eq!(meta.uid, Uid::new(1));
        assert_eq!(meta.generation.get(), 1);
        assert_eq!(meta.observed_generation.get(), 0);
        assert_eq!(meta.resource_version, ResourceVersion::new(1));
        assert_eq!(meta.created_at, Timestamp::new(10));
        assert_eq!(meta.updated_at, Timestamp::new(10));
        assert!(meta.deletion_timestamp.is_none());
        assert_eq!(meta.finalizers, Vec::<String>::new());
        assert_eq!(view.resource.spec, json!({"type": "dummy", "up": false}));
        assert_eq!(view.resource.status, Some(json!({})));
    }

    #[test]
    fn creates_plain_resource_without_status_and_applies_defaults() {
        // ARRANGE
        let mut store = new_store();
        let documents = [plain_doc("plain0")];

        // ACT
        let result = apply_now(&mut store, &documents, 5).unwrap();

        // ASSERT
        let view = store
            .get(
                "example.reconcile.dev/v1",
                "plains",
                &result.created[0].name,
            )
            .unwrap();
        assert_eq!(view.resource.meta.uid, Uid::new(1));
        assert_eq!(view.resource.status, None);
        assert_eq!(view.resource.spec, json!({"value": "unset"}));
    }

    #[test]
    fn noop_apply_skips_version_generation_event_and_persistence() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let feed_from = store.resource_version();
        let mut feed = store.watch(LINK_API, "links", feed_from).unwrap();
        drain_feed(&mut feed);
        let mut persist_calls = 0_u64;
        let mut persist = |_: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            Ok(())
        };
        let duplicate = [link_doc_spec(
            "link0",
            json!({"type": "dummy", "up": false}),
        )];

        // ACT
        let result = store
            .apply(&duplicate, Timestamp::new(50), &mut persist)
            .unwrap();

        // ASSERT
        assert_eq!(result.created, Vec::new());
        assert_eq!(result.updated.len(), 1);
        assert_eq!(result.resource_version, ResourceVersion::new(1));
        assert_eq!(persist_calls, 0);
        let view = store.get(LINK_API, "links", &duplicate[0].name).unwrap();
        assert_eq!(view.resource.meta.generation.get(), 1);
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(1));
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(10));
        assert_eq!(drain_feed(&mut feed), Vec::new());
    }

    #[test]
    fn spec_change_bumps_generation_and_preserves_metadata() {
        // ARRANGE
        let mut store = new_store();
        apply_now(
            &mut store,
            &[link_doc_spec("link0", link_spec_up(true))],
            10,
        )
        .unwrap();
        let key_name = Name::new("link0").unwrap();
        status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status_ready(true),
            20,
        )
        .unwrap();
        finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("reconcile.dev/link")],
            25,
        )
        .unwrap();
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);
        let changed = [link_doc_spec("link0", link_spec_up(false))];

        // ACT
        let result = apply_now(&mut store, &changed, 30).unwrap();

        // ASSERT
        assert_eq!(result.created, Vec::new());
        assert_eq!(result.updated.len(), 1);
        assert_eq!(result.resource_version, ResourceVersion::new(4));
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.generation.get(), 2);
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(4));
        assert_eq!(view.resource.meta.created_at, Timestamp::new(10));
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(30));
        assert_eq!(view.resource.meta.observed_generation.get(), 1);
        assert_eq!(view.resource.status, Some(status_ready(true)));
        assert_eq!(
            view.resource.meta.finalizers,
            vec![String::from("reconcile.dev/link")]
        );
        assert!(view.resource.meta.deletion_timestamp.is_none());
        let events = drain_feed(&mut feed);
        assert_eq!(events.len(), 1);
        let WatchEvent::Modified(ref snapshot) = events[0] else {
            panic!("expected modified event");
        };
        assert_eq!(snapshot.meta().generation.get(), 2);
        assert_eq!(snapshot.meta().resource_version, ResourceVersion::new(4));
    }

    #[test]
    fn batch_reports_created_updated_order_events_and_single_persistence() {
        // ARRANGE
        let mut store = new_store();
        apply_now(
            &mut store,
            &[link_doc_spec("existing", link_spec_up(false))],
            10,
        )
        .unwrap();
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);
        let mut persist_calls = 0_u64;
        let documents = [
            link_doc("new-a"),
            link_doc_spec("existing", link_spec_up(true)),
            link_doc("new-b"),
        ];
        let mut persist = |snapshot: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            assert_eq!(snapshot["resource_version"].as_u64(), Some(4));
            assert_eq!(snapshot["resource"].as_array().unwrap().len(), 3);

            Ok(())
        };

        // ACT
        let result = store
            .apply(&documents, Timestamp::new(20), &mut persist)
            .unwrap();

        // ASSERT
        assert_eq!(result.created.len(), 2);
        assert_eq!(result.created[0].name.as_str(), "new-a");
        assert_eq!(result.created[1].name.as_str(), "new-b");
        assert_eq!(result.updated.len(), 1);
        assert_eq!(result.updated[0].name.as_str(), "existing");
        assert_eq!(result.resource_version, ResourceVersion::new(4));
        assert_eq!(persist_calls, 1);
        let events = drain_feed(&mut feed);
        let types: Vec<&str> = events
            .iter()
            .map(|event| match *event {
                WatchEvent::Added(_) => "added",
                WatchEvent::Modified(_) => "modified",
                WatchEvent::Deleted(_) => "deleted",
                WatchEvent::Bookmark(_) => "bookmark",
                WatchEvent::Resync => "resync",
            })
            .collect();
        assert_eq!(types, vec!["added", "modified", "added"]);
        let versions: Vec<u64> = events
            .iter()
            .filter_map(WatchEvent::resource_version)
            .map(ResourceVersion::get)
            .collect();
        assert_eq!(versions, vec![2, 3, 4]);
    }

    #[test]
    fn batch_validation_failure_leaves_store_unmutated() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("existing")], 10).unwrap();
        let bad_spec = json!({"type": "dummy", "mtu": 100_i64});
        let documents = [link_doc("new-a"), link_doc_spec("bad", bad_spec)];
        let mut persist_calls = 0_u64;
        let mut persist = |_: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            Ok(())
        };

        // ACT
        let error = store
            .apply(&documents, Timestamp::new(20), &mut persist)
            .unwrap_err();

        // ASSERT
        assert_eq!(
            invalid_pairs(error),
            vec![(String::from("mtu"), String::from("out of range"))]
        );
        assert_eq!(persist_calls, 0);
        assert_eq!(store.resource_version(), ResourceVersion::new(1));
        assert_eq!(
            store
                .get(LINK_API, "links", &Name::new("new-a").unwrap())
                .unwrap_err(),
            StoreError::NotFound
        );
        let next = apply_now(&mut store, &[link_doc("after")], 30).unwrap();
        assert_eq!(next.resource_version, ResourceVersion::new(2));
        let view = store
            .get(LINK_API, "links", &Name::new("after").unwrap())
            .unwrap();
        assert_eq!(view.resource.meta.uid, Uid::new(2));
    }

    #[test]
    fn duplicate_batch_keys_are_rejected_before_mutation() {
        // ARRANGE
        let mut store = new_store();
        let mut persist_calls = 0_u64;
        let mut persist = |_: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            Ok(())
        };
        let documents = [link_doc("dup"), link_doc("dup")];

        // ACT
        let error = store
            .apply(&documents, Timestamp::new(10), &mut persist)
            .unwrap_err();

        // ASSERT
        let StoreError::Duplicate(key) = error else {
            panic!("expected duplicate error, got {error:?}");
        };
        assert_eq!(key.name.as_str(), "dup");
        assert_eq!(persist_calls, 0);
        assert_eq!(store.resource_version(), ResourceVersion::new(0));
        assert_eq!(
            store
                .get(LINK_API, "links", &Name::new("dup").unwrap())
                .unwrap_err(),
            StoreError::NotFound
        );
    }

    #[test]
    fn batch_conflict_leaves_earlier_documents_uncommitted() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = Name::new("link0").unwrap();
        finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("reconcile.dev/link")],
            20,
        )
        .unwrap();
        delete_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            25,
        )
        .unwrap();
        let before = store.snapshot();
        let mut persist_calls = 0_u64;
        let mut persist = |_: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            Ok(())
        };
        let documents = [
            link_doc("new-a"),
            link_doc_spec("link0", link_spec_up(true)),
        ];

        // ACT
        let error = store
            .apply(&documents, Timestamp::new(40), &mut persist)
            .unwrap_err();

        // ASSERT
        assert_eq!(
            error,
            StoreError::Conflict {
                uid: Uid::new(1),
                resource_version: ResourceVersion::new(3),
            }
        );
        assert_eq!(persist_calls, 0);
        assert_eq!(store.snapshot(), before);
        assert_eq!(
            store
                .get(LINK_API, "links", &Name::new("new-a").unwrap())
                .unwrap_err(),
            StoreError::NotFound
        );
    }

    #[test]
    fn terminating_spec_change_conflicts_but_same_spec_is_noop() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = Name::new("link0").unwrap();
        finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("reconcile.dev/link")],
            20,
        )
        .unwrap();
        let deleted = delete_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            30,
        )
        .unwrap();
        let mut persist_calls = 0_u64;
        let mut persist = |_: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            Ok(())
        };

        // ACT
        let same = store
            .apply(&[link_doc("link0")], Timestamp::new(40), &mut persist)
            .unwrap();
        let changed = store
            .apply(
                &[link_doc_spec("link0", link_spec_up(true))],
                Timestamp::new(50),
                &mut persist,
            )
            .unwrap_err();

        // ASSERT
        assert!(!deleted.deleted);
        assert_eq!(same.updated.len(), 1);
        assert_eq!(same.resource_version, ResourceVersion::new(3));
        assert_eq!(persist_calls, 0);
        assert_eq!(
            changed,
            StoreError::Conflict {
                uid: Uid::new(1),
                resource_version: ResourceVersion::new(3),
            }
        );
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.generation.get(), 1);
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(3));
        assert_eq!(view.resource.spec, json!({"type": "dummy", "up": false}));
    }

    #[test]
    fn name_and_schema_validation_errors_are_reported() {
        // ARRANGE
        let mut store = new_store();
        let long_doc = link_doc_spec("abcdefghijklmnop", link_spec());
        let extra_field = json!({"type": "dummy", "extra": true});
        let mut persist = noop;

        // ACT
        let name_error = store
            .apply(&[long_doc], Timestamp::new(1), &mut persist)
            .unwrap_err();
        let missing_error = store
            .apply(
                &[link_doc_spec("missing", json!({}))],
                Timestamp::new(1),
                &mut persist,
            )
            .unwrap_err();
        let extra_error = store
            .apply(
                &[link_doc_spec("extra", extra_field)],
                Timestamp::new(1),
                &mut persist,
            )
            .unwrap_err();

        // ASSERT
        assert_eq!(
            invalid_pairs(name_error),
            vec![(String::from("name"), String::from("too long"))]
        );
        assert_eq!(
            invalid_pairs(missing_error),
            vec![(String::from("type"), String::from("missing field"))]
        );
        assert_eq!(
            invalid_pairs(extra_error),
            vec![(String::from("extra"), String::from("unknown field"))]
        );
        assert_eq!(store.resource_version(), ResourceVersion::new(0));
    }

    #[test]
    fn unknown_kind_and_version_errors_do_not_mutate() {
        // ARRANGE
        let mut store = new_store();
        let unknown_version = document("missing.reconcile.dev/v1", LINK_KIND, "x", link_spec());
        let unknown_kind = document(LINK_API, "Missing", "x", link_spec());
        let mut persist = noop;

        // ACT
        let version_error = store
            .apply(&[unknown_version], Timestamp::new(1), &mut persist)
            .unwrap_err();
        let kind_error = store
            .apply(&[unknown_kind], Timestamp::new(1), &mut persist)
            .unwrap_err();

        // ASSERT
        assert_eq!(
            version_error,
            StoreError::UnknownApiVersion {
                api_version: String::from("missing.reconcile.dev/v1"),
            }
        );
        assert_eq!(
            kind_error,
            StoreError::UnknownKind {
                api_version: String::from(LINK_API),
                kind: String::from("Missing"),
            }
        );
        assert_eq!(store.resource_version(), ResourceVersion::new(0));
    }

    #[test]
    fn empty_batch_is_noop_without_persistence() {
        // ARRANGE
        let mut store = new_store();
        let mut persist_calls = 0_u64;
        let mut persist = |_: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            Ok(())
        };

        // ACT
        let result = store.apply(&[], Timestamp::new(10), &mut persist).unwrap();

        // ASSERT
        assert_eq!(result.created, Vec::new());
        assert_eq!(result.updated, Vec::new());
        assert_eq!(result.resource_version, ResourceVersion::new(0));
        assert_eq!(persist_calls, 0);
    }

    #[test]
    fn persistence_failure_rolls_back_batch_and_receives_planned_snapshot() {
        // ARRANGE
        let mut store = new_store();
        let documents = [link_doc("link0"), link_doc("link1")];
        let mut seen_entries = 0_usize;
        let mut seen_version = ResourceVersion::new(0);
        let mut persist = |snapshot: &Value| -> Result<(), PersistError> {
            seen_entries = snapshot["resource"].as_array().unwrap().len();
            seen_version = ResourceVersion::new(snapshot["resource_version"].as_u64().unwrap());
            Err(PersistError::new("disk full"))
        };

        // ACT
        let error = store
            .apply(&documents, Timestamp::new(10), &mut persist)
            .unwrap_err();

        // ASSERT
        assert_eq!(
            error,
            StoreError::Persistence(PersistError::new("disk full"))
        );
        assert_eq!(seen_entries, 2);
        assert_eq!(seen_version, ResourceVersion::new(2));
        assert_eq!(store.resource_version(), ResourceVersion::new(0));
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        let events = drain_feed(&mut feed);
        assert_eq!(events, vec![WatchEvent::Bookmark(ResourceVersion::new(0))]);
        let result = apply_now(&mut store, &[link_doc("next")], 20).unwrap();
        assert_eq!(result.resource_version, ResourceVersion::new(1));
        let view = store
            .get(LINK_API, "links", &Name::new("next").unwrap())
            .unwrap();
        assert_eq!(view.resource.meta.uid, Uid::new(1));
    }

    #[test]
    fn batch_persistence_callback_runs_once_before_commit() {
        // ARRANGE
        let mut store = new_store();
        let mut names: Vec<String> = Vec::new();
        let mut persist = |snapshot: &Value| -> Result<(), PersistError> {
            assert_eq!(snapshot["resource_version"].as_u64(), Some(2));
            let entries = snapshot["resource"].as_array().unwrap();
            names.extend(
                entries
                    .iter()
                    .map(|entry| String::from(entry["name"].as_str().unwrap())),
            );
            Ok(())
        };
        let documents = [link_doc("beta"), link_doc("alpha")];

        // ACT
        let result = store
            .apply(&documents, Timestamp::new(10), &mut persist)
            .unwrap();

        // ASSERT
        assert_eq!(result.resource_version, ResourceVersion::new(2));
        assert_eq!(names, vec![String::from("alpha"), String::from("beta")]);
        assert_eq!(store.resource_version(), ResourceVersion::new(2));
        assert_eq!(
            store
                .get(LINK_API, "links", &Name::new("alpha").unwrap())
                .unwrap()
                .resource
                .meta
                .uid,
            Uid::new(2)
        );
        assert_eq!(
            store
                .get(LINK_API, "links", &Name::new("beta").unwrap())
                .unwrap()
                .resource
                .meta
                .uid,
            Uid::new(1)
        );
    }

    #[test]
    fn validate_apply_rejects_raw_documents_with_context() {
        // ARRANGE
        let store = new_store();
        let spec = link_spec();
        let extra_spec = json!({"type": "dummy", "extra": true});
        let duplicate_spec = link_spec();
        let unknown_kind = [ApplyInput {
            api_version: LINK_API,
            kind: "Missing",
            name: "link0",
            spec: &spec,
        }];
        let unknown_version = [ApplyInput {
            api_version: "missing.reconcile.dev/v1",
            kind: LINK_KIND,
            name: "link0",
            spec: &spec,
        }];
        let empty_name = [ApplyInput {
            api_version: LINK_API,
            kind: LINK_KIND,
            name: "",
            spec: &spec,
        }];
        let bad_name = [ApplyInput {
            api_version: LINK_API,
            kind: LINK_KIND,
            name: "bad/name",
            spec: &spec,
        }];
        let bad_spec = [ApplyInput {
            api_version: LINK_API,
            kind: LINK_KIND,
            name: "link0",
            spec: &extra_spec,
        }];
        let duplicates = [
            ApplyInput {
                api_version: LINK_API,
                kind: LINK_KIND,
                name: "dup",
                spec: &duplicate_spec,
            },
            ApplyInput {
                api_version: LINK_API,
                kind: LINK_KIND,
                name: "dup",
                spec: &duplicate_spec,
            },
        ];

        // ACT
        let kind_error = store.validate_apply(&unknown_kind).unwrap_err();
        let version_error = store.validate_apply(&unknown_version).unwrap_err();
        let empty_error = apply_invalid_pairs(store.validate_apply(&empty_name).unwrap_err());
        let name_error = apply_invalid_pairs(store.validate_apply(&bad_name).unwrap_err());
        let spec_error = apply_invalid_pairs(store.validate_apply(&bad_spec).unwrap_err());
        let duplicate_error = store.validate_apply(&duplicates).unwrap_err();

        // ASSERT
        assert_eq!(
            kind_error,
            ApplyError::UnknownKind {
                api_version: String::from(LINK_API),
                kind: String::from("Missing"),
            }
        );
        assert_eq!(
            version_error,
            ApplyError::UnknownApiVersion {
                api_version: String::from("missing.reconcile.dev/v1"),
            }
        );
        assert_eq!(
            empty_error,
            (
                Some(String::from("Link ")),
                vec![(String::from("name"), String::from("name is empty"))]
            )
        );
        assert_eq!(
            name_error,
            (
                Some(String::from("Link bad/name")),
                vec![(String::from("name"), String::from("forbidden character"))]
            )
        );
        assert_eq!(
            spec_error,
            (
                Some(String::from("Link link0")),
                vec![(String::from("extra"), String::from("unknown field"))]
            )
        );
        let ApplyError::Duplicate(key) = duplicate_error else {
            panic!("expected duplicate error, got {duplicate_error:?}");
        };
        assert_eq!(key.name.as_str(), "dup");
        assert_eq!(store.resource_version(), ResourceVersion::new(0));
    }

    #[test]
    fn validate_apply_defaults_specs_and_apply_validated_commits() {
        // ARRANGE
        let mut store = new_store();
        let spec = link_spec();
        let input = [ApplyInput {
            api_version: LINK_API,
            kind: LINK_KIND,
            name: "link0",
            spec: &spec,
        }];
        let mut persist = noop;

        // ACT
        let validated = store.validate_apply(&input).unwrap();
        let before = store.resource_version();
        let result = store
            .apply_validated(validated, Timestamp::new(10), &mut persist)
            .unwrap();

        // ASSERT
        assert_eq!(before, ResourceVersion::new(0));
        assert_eq!(result.created.len(), 1);
        assert_eq!(result.created[0].name.as_str(), "link0");
        assert_eq!(result.resource_version, ResourceVersion::new(1));
        let view = store
            .get(LINK_API, "links", &Name::new("link0").unwrap())
            .unwrap();
        assert_eq!(view.resource.spec, json!({"type": "dummy", "up": false}));
        assert_eq!(view.resource.status, Some(json!({})));
    }

    fn apply_invalid_pairs(error: ApplyError) -> (Option<String>, Vec<(String, String)>) {
        let ApplyError::Invalid { document, errors } = error else {
            panic!("expected invalid apply error, got {error:?}");
        };
        let pairs = errors
            .iter()
            .map(|error| {
                (
                    String::from(error.field.as_str()),
                    String::from(error.reason.as_str()),
                )
            })
            .collect();

        (document, pairs)
    }
}
