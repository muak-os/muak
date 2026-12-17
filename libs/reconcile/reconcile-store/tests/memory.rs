//! Behaviour tests for the in-memory store.

pub mod common;

#[cfg(test)]
mod tests {
    use reconcile_core::definition::ValidationError;
    use reconcile_core::key::{ApiVersion, Key, Kind};
    use reconcile_core::meta::{Generation, ResourceVersion, Uid};
    use reconcile_core::text::{FieldPath, Reason};
    use reconcile_store::document::Document;
    use reconcile_store::errors::StoreError;
    use reconcile_store::events::{TryRecvError, WatchEvent};
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{FinalizerOutcome, Precondition, Selector, Store as _};
    use reconcile_store::updates::StatusUpdate;

    use super::common::{
        API_VERSION, KIND, NO_STATUS_KIND, NoStatusSpec, NoStatusStatus, PAIR_KIND, PairSpec,
        TestSpec, TestStatus, key, no_status_key, now, pair_key, registry,
    };

    fn status_update() -> StatusUpdate {
        StatusUpdate::new(Generation::new(1), TestStatus { ready: true })
    }

    fn single_invalid(error: StoreError) -> ValidationError {
        let StoreError::Invalid(errors) = error else {
            panic!("expected an invalid error");
        };
        assert_eq!(errors.len(), 1);
        errors.iter().next().expect("one error").clone()
    }

    #[test]
    fn apply_creates_a_new_resource() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];

        // ACT
        let result = store.apply(&documents, now(10)).unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(result.created, vec![key("a")]);
        assert_eq!(result.updated, Vec::new());
        assert_eq!(result.deleted, Vec::new());
        assert_eq!(result.resource_version, ResourceVersion::new(1));
        assert_eq!(view.meta().generation.get(), 1);
        assert_eq!(view.meta().resource_version.get(), 1);
        assert_eq!(view.meta().uid, Uid::new(1));
        assert_eq!(view.spec().downcast_ref::<TestSpec>().unwrap().value, 1);
        assert!(!view.status().downcast_ref::<TestStatus>().unwrap().ready);
    }

    #[test]
    fn apply_with_identical_spec_is_a_no_op() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let result = store.apply(&documents, now(20)).unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(result.created, Vec::new());
        assert_eq!(result.updated, Vec::new());
        assert_eq!(view.meta().generation.get(), 1);
        assert_eq!(view.meta().resource_version.get(), 1);
    }

    #[test]
    fn apply_with_identical_spec_keeps_the_stored_allocation() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let before = store.get(&key("a")).unwrap().unwrap();

        // ACT
        store.apply(&documents, now(20)).unwrap();
        let after = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert!(core::ptr::eq(before.meta(), after.meta()));
    }

    #[test]
    fn apply_with_a_changed_spec_bumps_generation() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        let result = store.apply(&changed, now(20)).unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(result.updated, vec![key("a")]);
        assert_eq!(result.created, Vec::new());
        assert_eq!(view.meta().generation.get(), 2);
        assert_eq!(view.meta().resource_version.get(), 2);
        assert_eq!(view.meta().uid, Uid::new(1));
        assert_eq!(view.spec().downcast_ref::<TestSpec>().unwrap().value, 2);
    }

    #[test]
    fn invalid_apply_leaves_the_store_untouched() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [
            Document::new(API_VERSION, KIND, key("good").name, TestSpec { value: 1 }),
            Document::new(API_VERSION, KIND, key("bad").name, TestSpec { value: 0 }),
        ];

        // ACT
        let result = store.apply(&documents, now(10));

        // ASSERT
        let error = single_invalid(result.expect_err("invalid"));
        assert_eq!(error.field.as_str(), "value");
        assert_eq!(error.reason.as_str(), "Zero");
        assert!(store.get(&key("good")).unwrap().is_none());
        assert!(store.get(&key("bad")).unwrap().is_none());
    }

    #[test]
    fn invalid_apply_reports_every_failure_in_order() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [
            Document::new(
                API_VERSION,
                PAIR_KIND,
                pair_key("good").name,
                PairSpec { value: 1 },
            ),
            Document::new(
                API_VERSION,
                PAIR_KIND,
                pair_key("bad").name,
                PairSpec { value: 0 },
            ),
        ];

        // ACT
        let result = store.apply(&documents, now(10));

        // ASSERT
        let Err(StoreError::Invalid(errors)) = result else {
            panic!("expected an invalid error");
        };
        assert_eq!(errors.len(), 2);
        let rendered: Vec<_> = errors
            .iter()
            .map(|error| (error.field.as_str(), error.reason.as_str()))
            .collect();
        assert_eq!(
            rendered,
            vec![("value", "Zero"), ("value", "MustBePositive")]
        );
        assert!(store.get(&pair_key("good")).unwrap().is_none());
        assert!(store.get(&pair_key("bad")).unwrap().is_none());
    }

    #[test]
    fn duplicate_identity_is_rejected() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [
            Document::new(API_VERSION, KIND, key("dup").name, TestSpec { value: 1 }),
            Document::new(API_VERSION, KIND, key("dup").name, TestSpec { value: 2 }),
        ];

        // ACT
        let result = store.apply(&documents, now(10));

        // ASSERT
        assert_eq!(result, Err(StoreError::Duplicate));
        assert!(store.get(&key("dup")).unwrap().is_none());
    }

    #[test]
    fn apply_rejects_unknown_kind_and_wrong_types() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let unknown_kind = [Document::new(
            API_VERSION,
            Kind::new("Missing"),
            key("a").name,
            TestSpec { value: 1 },
        )];
        let wrong_api = [Document::new(
            ApiVersion::new("muak.dev/v2"),
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        let wrong_spec = [Document::new(API_VERSION, KIND, key("a").name, 5_u32)];

        // ACT
        let unknown = store.apply(&unknown_kind, now(10));
        let api = store.apply(&wrong_api, now(10));
        let spec = store.apply(&wrong_spec, now(10));

        // ASSERT
        let error = single_invalid(unknown.expect_err("invalid"));
        assert_eq!(error.field.as_str(), "kind");
        assert_eq!(error.reason.as_str(), "UnknownKind");
        let error = single_invalid(api.expect_err("invalid"));
        assert_eq!(error.field.as_str(), "api_version");
        assert_eq!(error.reason.as_str(), "UnknownApiVersion");
        assert_eq!(spec, Err(StoreError::TypeMismatch));
    }

    #[test]
    fn update_status_bumps_version_not_generation() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let version = store
            .update_status(&key("a"), status_update(), Precondition::default(), now(20))
            .unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();
        let wrong = store.update_status(
            &key("a"),
            StatusUpdate::new(Generation::new(1), 5_u32),
            Precondition::default(),
            now(30),
        );

        // ASSERT
        assert_eq!(version, ResourceVersion::new(2));
        assert_eq!(view.meta().generation.get(), 1);
        assert_eq!(view.meta().resource_version.get(), 2);
        assert_eq!(view.meta().observed_generation, Generation::new(1));
        assert_eq!(view.meta().updated_at, now(20));
        assert!(view.status().downcast_ref::<TestStatus>().unwrap().ready);
        assert_eq!(wrong, Err(StoreError::TypeMismatch));
    }

    #[test]
    fn preconditions_reject_wrong_uid_and_stale_version() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let stored = store.get(&key("a")).unwrap().unwrap();
        let conflict = StoreError::Conflict {
            uid: stored.meta().uid,
            resource_version: stored.meta().resource_version,
        };
        let wrong_uid = Precondition {
            uid: Some(Uid::new(99)),
            resource_version: None,
        };
        let stale = Precondition {
            uid: None,
            resource_version: Some(ResourceVersion::new(99)),
        };

        // ACT
        let status_wrong_uid = store.update_status(&key("a"), status_update(), wrong_uid, now(20));
        let status_stale = store.update_status(&key("a"), status_update(), stale, now(20));
        let delete_wrong_uid = store.delete(&key("a"), wrong_uid, now(20));
        let delete_stale = store.delete(&key("a"), stale, now(20));
        let add_wrong_uid = store.add_finalizer(&key("a"), "f", wrong_uid, now(20));
        let add_stale = store.add_finalizer(&key("a"), "f", stale, now(20));
        let remove_wrong_uid = store.remove_finalizer(&key("a"), "f", wrong_uid, now(20));
        let remove_stale = store.remove_finalizer(&key("a"), "f", stale, now(20));

        // ASSERT
        assert_eq!(stored.meta().uid, Uid::new(1));
        assert_eq!(stored.meta().resource_version, ResourceVersion::new(1));
        assert_eq!(status_wrong_uid, Err(conflict.clone()));
        assert_eq!(status_stale, Err(conflict.clone()));
        assert_eq!(delete_wrong_uid, Err(conflict.clone()));
        assert_eq!(delete_stale, Err(conflict.clone()));
        assert_eq!(add_wrong_uid, Err(conflict.clone()));
        assert_eq!(add_stale, Err(conflict.clone()));
        assert_eq!(remove_wrong_uid, Err(conflict.clone()));
        assert_eq!(remove_stale, Err(conflict));
    }

    #[test]
    fn delete_removes_a_resource_without_finalizers() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::new(1));

        // ACT
        let first = store.delete(&key("a"), Precondition::default(), now(20));
        let second = store.delete(&key("a"), Precondition::default(), now(30));

        // ASSERT
        assert_eq!(first, Ok(()));
        assert!(store.get(&key("a")).unwrap().is_none());
        assert_eq!(second, Err(StoreError::NotFound));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));
        let WatchEvent::Deleted(view) = stream.try_recv().unwrap() else {
            panic!("expected a deleted event");
        };
        assert_eq!(*view.key(), key("a"));
    }

    #[test]
    fn delete_waits_for_finalizers_before_removing() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let added = store
            .add_finalizer(&key("a"), "muak.dev/f", Precondition::default(), now(20))
            .unwrap();
        store
            .delete(&key("a"), Precondition::default(), now(30))
            .unwrap();
        let terminating = store.get(&key("a")).unwrap().unwrap();
        let blocked = store.add_finalizer(
            &key("a"),
            "muak.dev/other",
            Precondition::default(),
            now(40),
        );
        let removed = store
            .remove_finalizer(&key("a"), "muak.dev/f", Precondition::default(), now(50))
            .unwrap();

        // ASSERT
        assert_eq!(added, ResourceVersion::new(2));
        assert_eq!(terminating.meta().deletion_timestamp, Some(now(30)));
        assert_eq!(terminating.meta().resource_version, ResourceVersion::new(3));
        assert_eq!(
            blocked,
            Err(StoreError::Conflict {
                uid: terminating.meta().uid,
                resource_version: terminating.meta().resource_version,
            })
        );
        assert_eq!(removed, FinalizerOutcome::Removed(ResourceVersion::new(4)));
        assert!(store.get(&key("a")).unwrap().is_none());
    }

    #[test]
    fn terminating_resource_rejects_a_present_finalizer() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        store
            .add_finalizer(&key("a"), "muak.dev/f", Precondition::default(), now(20))
            .unwrap();
        store
            .delete(&key("a"), Precondition::default(), now(30))
            .unwrap();
        let stored = store.get(&key("a")).unwrap().unwrap();

        // ACT
        let readded =
            store.add_finalizer(&key("a"), "muak.dev/f", Precondition::default(), now(40));

        // ASSERT
        assert_eq!(stored.meta().resource_version, ResourceVersion::new(3));
        assert_eq!(
            readded,
            Err(StoreError::Conflict {
                uid: stored.meta().uid,
                resource_version: stored.meta().resource_version,
            })
        );
    }

    #[test]
    fn removing_one_of_two_finalizers_keeps_a_terminating_resource() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        store
            .add_finalizer(
                &key("a"),
                "muak.dev/first",
                Precondition::default(),
                now(20),
            )
            .unwrap();
        store
            .add_finalizer(
                &key("a"),
                "muak.dev/second",
                Precondition::default(),
                now(30),
            )
            .unwrap();
        store
            .delete(&key("a"), Precondition::default(), now(40))
            .unwrap();

        // ACT
        let updated = store.remove_finalizer(
            &key("a"),
            "muak.dev/first",
            Precondition::default(),
            now(50),
        );
        let terminating = store.get(&key("a")).unwrap().unwrap();
        let removed = store.remove_finalizer(
            &key("a"),
            "muak.dev/second",
            Precondition::default(),
            now(60),
        );

        // ASSERT
        assert_eq!(
            updated,
            Ok(FinalizerOutcome::Updated(ResourceVersion::new(5)))
        );
        assert_eq!(terminating.meta().finalizers.len(), 1);
        assert!(!terminating.meta().finalizers.contains("muak.dev/first"));
        assert_eq!(terminating.meta().deletion_timestamp, Some(now(40)));
        assert_eq!(terminating.meta().resource_version, ResourceVersion::new(5));
        assert_eq!(
            removed,
            Ok(FinalizerOutcome::Removed(ResourceVersion::new(6)))
        );
        assert!(store.get(&key("a")).unwrap().is_none());
    }

    #[test]
    fn watch_replays_the_initial_state() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [
            Document::new(API_VERSION, KIND, key("a").name, TestSpec { value: 1 }),
            Document::new(API_VERSION, KIND, key("b").name, TestSpec { value: 1 }),
        ];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let stream = store.watch(KIND, ResourceVersion::default());

        // ASSERT
        let WatchEvent::Added(first) = stream.try_recv().unwrap() else {
            panic!("expected an added event");
        };
        assert_eq!(*first.key(), key("a"));
        let WatchEvent::Added(second) = stream.try_recv().unwrap() else {
            panic!("expected an added event");
        };
        assert_eq!(*second.key(), key("b"));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(2)
        ));
    }

    #[test]
    fn watch_delivers_live_updates() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::default());
        stream.try_recv().unwrap();
        stream.try_recv().unwrap();
        let before = store.get(&key("a")).unwrap().unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        store.apply(&changed, now(20)).unwrap();

        // ASSERT
        let WatchEvent::Modified { new } = stream.try_recv().unwrap() else {
            panic!("expected a modified event");
        };
        assert_eq!(before.spec().downcast_ref::<TestSpec>().unwrap().value, 1);
        assert_eq!(new.spec().downcast_ref::<TestSpec>().unwrap().value, 2);
    }

    #[test]
    fn reads_and_watch_events_share_one_resource_allocation() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::default());
        let WatchEvent::Added(replayed) = stream.try_recv().unwrap() else {
            panic!("expected an added event");
        };
        stream.try_recv().unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        let first = store.get(&key("a")).unwrap().unwrap();
        let second = store.get(&key("a")).unwrap().unwrap();
        store.apply(&changed, now(20)).unwrap();
        let current = store.get(&key("a")).unwrap().unwrap();
        let WatchEvent::Modified { new } = stream.try_recv().unwrap() else {
            panic!("expected a modified event");
        };

        // ASSERT
        assert!(core::ptr::eq(first.meta(), second.meta()));
        assert!(core::ptr::eq(first.meta(), replayed.meta()));
        assert!(core::ptr::eq(current.meta(), new.meta()));
        assert_eq!(first.spec().downcast_ref::<TestSpec>().unwrap().value, 1);
    }

    #[test]
    fn watch_replays_history_after_a_version() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];
        store.apply(&changed, now(20)).unwrap();

        // ACT
        let stream = store.watch(KIND, ResourceVersion::new(1));

        // ASSERT
        let WatchEvent::Modified { new } = stream.try_recv().unwrap() else {
            panic!("expected a modified event");
        };
        assert_eq!(new.spec().downcast_ref::<TestSpec>().unwrap().value, 2);
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(2)
        ));
    }

    #[test]
    fn watch_from_the_future_resyncs_and_list_filters_by_kind() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [
            Document::new(API_VERSION, KIND, key("a").name, TestSpec { value: 1 }),
            Document::new(API_VERSION, KIND, key("b").name, TestSpec { value: 1 }),
        ];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let stream = store.watch(KIND, ResourceVersion::new(5));
        let listed = store.list(KIND, &Selector::all()).unwrap();
        let other = store.list(Kind::new("Other"), &Selector::all()).unwrap();

        // ASSERT
        assert!(matches!(stream.try_recv().unwrap(), WatchEvent::Resync));
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Disconnected);
        assert!(stream.recv().is_none());
        assert_eq!(listed.items.len(), 2);
        assert_eq!(other.items.len(), 0);
    }

    #[test]
    fn list_reports_the_resource_version_of_the_snapshot() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [
            Document::new(API_VERSION, KIND, key("a").name, TestSpec { value: 1 }),
            Document::new(API_VERSION, KIND, key("b").name, TestSpec { value: 1 }),
        ];
        let applied = store.apply(&documents, now(10)).unwrap();

        // ACT
        let first = store.list(KIND, &Selector::all()).unwrap();
        let absent = store.list(Kind::new("Other"), &Selector::all()).unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];
        let updated = store.apply(&changed, now(20)).unwrap();
        let listed = store.list(KIND, &Selector::all()).unwrap();
        let stream = store.watch(KIND, listed.resource_version);
        let bookmark = stream.try_recv().unwrap();
        let after_bookmark = stream.try_recv();

        // ASSERT
        assert_eq!(first.items.len(), 2);
        assert_eq!(first.resource_version, applied.resource_version);
        assert_eq!(first.resource_version, ResourceVersion::new(2));
        assert!(absent.items.is_empty());
        assert_eq!(absent.resource_version, applied.resource_version);
        assert_eq!(listed.resource_version, updated.resource_version);
        assert_eq!(listed.resource_version, ResourceVersion::new(3));
        assert!(matches!(
            bookmark,
            WatchEvent::Bookmark(version) if version == listed.resource_version
        ));
        assert_eq!(after_bookmark.unwrap_err(), TryRecvError::Empty);
    }

    #[test]
    fn watch_resyncs_when_history_was_truncated() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        for value in 2..=1026 {
            let changed = [Document::new(
                API_VERSION,
                KIND,
                key("a").name,
                TestSpec { value },
            )];
            store.apply(&changed, now(10)).unwrap();
        }

        // ACT
        let stream = store.watch(KIND, ResourceVersion::new(1));

        // ASSERT
        assert!(matches!(stream.try_recv().unwrap(), WatchEvent::Resync));
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Disconnected);
        assert!(stream.recv().is_none());
    }

    #[test]
    fn finalizer_set_stops_accepting_after_capacity() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        for finalizer in ["f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7"] {
            store
                .add_finalizer(&key("a"), finalizer, Precondition::default(), now(20))
                .unwrap();
        }
        let stored = store.get(&key("a")).unwrap().unwrap();

        // ACT
        let ninth = store.add_finalizer(&key("a"), "f8", Precondition::default(), now(30));

        // ASSERT
        assert_eq!(stored.meta().resource_version, ResourceVersion::new(9));
        assert_eq!(
            ninth,
            Err(StoreError::Conflict {
                uid: stored.meta().uid,
                resource_version: stored.meta().resource_version,
            })
        );
    }

    #[test]
    fn readding_a_finalizer_to_a_full_set_reports_the_unchanged_version() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        for finalizer in ["f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7"] {
            store
                .add_finalizer(&key("a"), finalizer, Precondition::default(), now(20))
                .unwrap();
        }
        let full_version = store
            .get(&key("a"))
            .unwrap()
            .unwrap()
            .meta()
            .resource_version;

        // ACT
        let duplicate = store.add_finalizer(&key("a"), "f7", Precondition::default(), now(30));

        // ASSERT
        assert_eq!(duplicate, Ok(full_version));
    }

    #[test]
    fn readding_the_same_finalizer_is_idempotent() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let first = store
            .add_finalizer(&key("a"), "f", Precondition::default(), now(20))
            .unwrap();
        let second = store
            .add_finalizer(&key("a"), "f", Precondition::default(), now(30))
            .unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(first, ResourceVersion::new(2));
        assert_eq!(second, first);
        assert_eq!(view.meta().finalizers.len(), 1);
    }

    #[test]
    fn writes_to_a_missing_key_report_not_found() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let missing = key("missing");

        // ACT
        let add = store.add_finalizer(&missing, "f", Precondition::default(), now(10));
        let remove = store.remove_finalizer(&missing, "f", Precondition::default(), now(10));
        let status =
            store.update_status(&missing, status_update(), Precondition::default(), now(10));

        // ASSERT
        assert_eq!(add, Err(StoreError::NotFound));
        assert_eq!(remove, Err(StoreError::NotFound));
        assert_eq!(status, Err(StoreError::NotFound));
    }

    #[test]
    fn uids_are_not_reused_after_delete() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let first = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&first, now(10)).unwrap();
        store
            .delete(&key("a"), Precondition::default(), now(20))
            .unwrap();
        let second = [Document::new(
            API_VERSION,
            KIND,
            key("b").name,
            TestSpec { value: 1 },
        )];

        // ACT
        store.apply(&second, now(30)).unwrap();
        let view = store.get(&key("b")).unwrap().unwrap();

        // ASSERT
        assert_eq!(view.meta().uid, Uid::new(2));
    }

    #[test]
    fn spec_update_preserves_status_and_observed_generation() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        store
            .update_status(&key("a"), status_update(), Precondition::default(), now(20))
            .unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        store.apply(&changed, now(30)).unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert!(view.status().downcast_ref::<TestStatus>().unwrap().ready);
        assert_eq!(view.meta().observed_generation, Generation::new(1));
        assert_eq!(view.meta().generation.get(), 2);
        assert_eq!(view.meta().resource_version.get(), 3);
    }

    #[test]
    fn apply_creates_and_updates_in_one_call() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        let mixed = [
            Document::new(API_VERSION, KIND, key("a").name, TestSpec { value: 2 }),
            Document::new(API_VERSION, KIND, key("b").name, TestSpec { value: 1 }),
        ];

        // ACT
        let result = store.apply(&mixed, now(20)).unwrap();

        // ASSERT
        assert_eq!(result.updated, vec![key("a")]);
        assert_eq!(result.created, vec![key("b")]);
        assert_eq!(result.resource_version, ResourceVersion::new(3));
    }

    #[test]
    fn status_subresource_disabled_rejects_status_writes() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            NO_STATUS_KIND,
            no_status_key("a").name,
            NoStatusSpec { value: 1 },
        )];
        let applied = store.apply(&documents, now(10)).unwrap();

        // ACT
        let update = store.update_status(
            &no_status_key("a"),
            StatusUpdate::new(Generation::new(1), NoStatusStatus { ready: true }),
            Precondition::default(),
            now(20),
        );

        // ASSERT
        assert_eq!(applied.created, vec![no_status_key("a")]);
        let error = single_invalid(update.expect_err("invalid"));
        assert_eq!(error.field.as_str(), "status");
        assert_eq!(error.reason.as_str(), "NoStatusSubresource");
    }

    #[test]
    fn failed_apply_does_not_commit_earlier_updates_or_consume_a_version() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        let mixed = [
            Document::new(API_VERSION, KIND, key("a").name, TestSpec { value: 2 }),
            Document::new(API_VERSION, KIND, key("b").name, TestSpec { value: 0 }),
        ];

        // ACT
        let failed = store.apply(&mixed, now(20));
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];
        let retried = store.apply(&changed, now(30)).unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        let error = single_invalid(failed.expect_err("invalid"));
        assert_eq!(error.field.as_str(), "value");
        assert_eq!(error.reason.as_str(), "Zero");
        assert_eq!(retried.updated, vec![key("a")]);
        assert_eq!(view.spec().downcast_ref::<TestSpec>().unwrap().value, 2);
        assert_eq!(view.meta().generation.get(), 2);
        assert_eq!(view.meta().resource_version.get(), 2);
    }

    #[test]
    fn failed_apply_does_not_consume_the_next_uid() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let mixed = [
            Document::new(API_VERSION, KIND, key("bad").name, TestSpec { value: 1 }),
            Document::new(API_VERSION, KIND, key("worse").name, TestSpec { value: 0 }),
        ];
        store.apply(&mixed, now(10)).unwrap_err();
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("ok").name,
            TestSpec { value: 1 },
        )];

        // ACT
        store.apply(&created, now(20)).unwrap();
        let view = store.get(&key("ok")).unwrap().unwrap();

        // ASSERT
        assert_eq!(view.meta().uid, Uid::new(1));
    }

    #[test]
    fn identical_spec_emits_only_the_bookmark() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::new(1));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));

        // ACT
        store.apply(&documents, now(20)).unwrap();

        // ASSERT
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[test]
    fn deleting_a_terminating_resource_twice_is_a_no_op() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        store
            .add_finalizer(&key("a"), "muak.dev/hold", Precondition::default(), now(20))
            .unwrap();
        let stream = store.watch(KIND, ResourceVersion::new(2));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(2)
        ));

        // ACT
        let first = store.delete(&key("a"), Precondition::default(), now(30));
        let second = store.delete(&key("a"), Precondition::default(), now(40));
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(first, Ok(()));
        assert_eq!(second, Ok(()));
        assert_eq!(view.meta().resource_version, ResourceVersion::new(3));
        assert_eq!(view.meta().deletion_timestamp, Some(now(30)));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Modified { .. }
        ));
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[test]
    fn removing_an_absent_finalizer_reports_the_unchanged_version() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let outcome = store.remove_finalizer(
            &key("a"),
            "muak.dev/absent",
            Precondition::default(),
            now(20),
        );
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(
            outcome,
            Ok(FinalizerOutcome::Updated(ResourceVersion::new(1)))
        );
        assert_eq!(view.meta().resource_version, ResourceVersion::new(1));
        assert_eq!(view.meta().generation.get(), 1);
    }

    #[test]
    fn watch_replays_at_the_history_front_and_resyncs_before_it() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        for value in 2..=1026 {
            let changed = [Document::new(
                API_VERSION,
                KIND,
                key("a").name,
                TestSpec { value },
            )];
            store.apply(&changed, now(10)).unwrap();
        }

        // ACT
        let replayed = store.watch(KIND, ResourceVersion::new(2));
        let resynced = store.watch(KIND, ResourceVersion::new(1));

        // ASSERT
        assert!(matches!(
            replayed.try_recv().unwrap(),
            WatchEvent::Modified { .. }
        ));
        assert!(matches!(resynced.try_recv().unwrap(), WatchEvent::Resync));
        assert_eq!(resynced.try_recv().unwrap_err(), TryRecvError::Disconnected);
        assert!(resynced.recv().is_none());
    }

    #[test]
    fn watch_replay_filters_by_kind() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [
            Document::new(API_VERSION, KIND, key("a").name, TestSpec { value: 1 }),
            Document::new(
                API_VERSION,
                NO_STATUS_KIND,
                no_status_key("b").name,
                NoStatusSpec { value: 1 },
            ),
        ];
        store.apply(&documents, now(10)).unwrap();
        let changed = [
            Document::new(API_VERSION, KIND, key("a").name, TestSpec { value: 2 }),
            Document::new(
                API_VERSION,
                NO_STATUS_KIND,
                no_status_key("b").name,
                NoStatusSpec { value: 2 },
            ),
        ];
        store.apply(&changed, now(20)).unwrap();

        // ACT
        let stream = store.watch(KIND, ResourceVersion::default());
        let replayed = store.watch(KIND, ResourceVersion::new(1));

        // ASSERT
        let WatchEvent::Added(view) = stream.try_recv().unwrap() else {
            panic!("expected an added event");
        };
        assert_eq!(*view.key(), key("a"));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(4)
        ));
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Empty);
        let WatchEvent::Modified { new } = replayed.try_recv().unwrap() else {
            panic!("expected a modified event");
        };
        assert_eq!(*new.key(), key("a"));
        assert!(matches!(
            replayed.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(4)
        ));
        assert_eq!(replayed.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[test]
    fn history_rings_are_kept_per_kind() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        for value in 2..=1026 {
            let changed = [Document::new(
                API_VERSION,
                NO_STATUS_KIND,
                no_status_key("b").name,
                NoStatusSpec { value },
            )];
            store.apply(&changed, now(10)).unwrap();
        }

        // ACT
        let stream = store.watch(KIND, ResourceVersion::new(1));
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];
        store.apply(&changed, now(20)).unwrap();

        // ASSERT
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1026)
        ));
        let WatchEvent::Modified { new } = stream.try_recv().unwrap() else {
            panic!("expected a modified event");
        };
        assert_eq!(new.meta().resource_version, ResourceVersion::new(1027));
    }

    #[test]
    fn watch_kind_without_history_does_not_resync() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents: Vec<_> = (1..=1026)
            .map(|value| {
                Document::new(
                    API_VERSION,
                    NO_STATUS_KIND,
                    no_status_key(&format!("n{value}")).name,
                    NoStatusSpec { value },
                )
            })
            .collect();
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let stream = store.watch(KIND, ResourceVersion::new(1));
        let bookmark = stream.try_recv().unwrap();
        let empty = stream.try_recv().unwrap_err();
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(20)).unwrap();
        let event = stream.try_recv().unwrap();

        // ASSERT
        assert!(matches!(
            bookmark,
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1026)
        ));
        assert_eq!(empty, TryRecvError::Empty);
        let WatchEvent::Added(view) = event else {
            panic!("expected an added event");
        };
        assert_eq!(*view.key(), key("a"));
        assert_eq!(view.meta().resource_version, ResourceVersion::new(1027));
    }

    #[test]
    fn update_status_rejects_observed_generation_ahead_of_the_resource() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let update = store.update_status(
            &key("a"),
            StatusUpdate::new(Generation::new(2), TestStatus { ready: true }),
            Precondition::default(),
            now(20),
        );
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        let error = single_invalid(update.expect_err("invalid"));
        assert_eq!(error.field.as_str(), "observed_generation");
        assert_eq!(error.reason.as_str(), "AheadOfGeneration");
        assert!(!view.status().downcast_ref::<TestStatus>().unwrap().ready);
        assert_eq!(view.meta().resource_version, ResourceVersion::new(1));
    }

    #[test]
    fn update_status_accepts_observed_generation_equal_to_the_resource() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();

        // ACT
        let version = store
            .update_status(
                &key("a"),
                StatusUpdate::new(Generation::new(1), TestStatus { ready: true }),
                Precondition::default(),
                now(20),
            )
            .unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(2));
        assert_eq!(view.meta().observed_generation, Generation::new(1));
        assert!(view.status().downcast_ref::<TestStatus>().unwrap().ready);
    }

    #[test]
    fn unsubscribe_stops_events_from_a_watcher() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::new(1));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));
        let id = stream.id();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        store.unsubscribe(id);
        store.apply(&changed, now(20)).unwrap();

        // ASSERT
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Disconnected);
    }

    #[test]
    fn unsubscribing_an_unknown_id_is_a_no_op() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::new(1));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        store.unsubscribe(u64::MAX);
        store.apply(&changed, now(20)).unwrap();

        // ASSERT
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Modified { .. }
        ));
    }

    #[test]
    fn unsubscribing_one_watcher_twice_keeps_another_watcher_alive() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let kept = store.watch(KIND, ResourceVersion::new(1));
        let dropped = store.watch(KIND, ResourceVersion::new(1));
        assert!(matches!(
            kept.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));
        assert!(matches!(
            dropped.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));
        let dropped_id = dropped.id();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        let store_ref: &MemoryStore = &store;
        store_ref.unsubscribe(dropped_id);
        store_ref.unsubscribe(dropped_id);
        store.apply(&changed, now(20)).unwrap();

        // ASSERT
        assert_eq!(dropped.try_recv().unwrap_err(), TryRecvError::Disconnected);
        assert!(matches!(
            kept.try_recv().unwrap(),
            WatchEvent::Modified { .. }
        ));
    }

    #[test]
    fn a_closed_stream_id_cannot_remove_a_live_watcher() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::new(1));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        store.unsubscribe(0);
        store.apply(&changed, now(20)).unwrap();

        // ASSERT
        assert_eq!(stream.id(), 1);
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Modified { .. }
        ));
    }

    #[test]
    fn a_lagging_watcher_observes_a_resync() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::new(1));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));

        // ACT
        for value in 2..=1100 {
            let changed = [Document::new(
                API_VERSION,
                KIND,
                key("a").name,
                TestSpec { value },
            )];
            store.apply(&changed, now(10)).unwrap();
        }
        let mut events = Vec::new();
        while let Ok(event) = stream.try_recv() {
            events.push(event);
        }

        // ASSERT
        assert_eq!(events.len(), 1);
        assert!(matches!(events.first(), Some(WatchEvent::Resync)));
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Disconnected);
        assert!(stream.recv().is_none());
    }

    #[test]
    fn watch_replays_every_resource_when_the_store_exceeds_the_queue_capacity() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let resource_count: usize = 1100;
        let names: Vec<String> = (0..resource_count)
            .map(|index| format!("doc-{index:04}"))
            .collect();
        let documents: Vec<Document> = names
            .iter()
            .map(|name| Document::new(API_VERSION, KIND, key(name).name, TestSpec { value: 1 }))
            .collect();
        let applied = store.apply(&documents, now(10)).unwrap();
        assert_eq!(applied.resource_version, ResourceVersion::new(1100));

        // ACT
        let stream = store.watch(KIND, ResourceVersion::default());
        let mut events = Vec::new();
        while let Ok(event) = stream.try_recv() {
            events.push(event);
        }

        // ASSERT
        let mut events = events.into_iter();
        let added_keys: Vec<Key> = events
            .by_ref()
            .take(resource_count)
            .map(|event| match event {
                WatchEvent::Added(view) => *view.key(),
                WatchEvent::Modified { .. }
                | WatchEvent::Deleted(_)
                | WatchEvent::Bookmark(_)
                | WatchEvent::Resync => panic!("expected only added events"),
            })
            .collect();
        let expected_keys: Vec<Key> = names.iter().map(|name| key(name)).collect();
        assert_eq!(added_keys, expected_keys);
        assert!(matches!(
            events.next(),
            Some(WatchEvent::Bookmark(version)) if version == applied.resource_version
        ));
        assert!(events.next().is_none());
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[test]
    fn identical_status_write_is_a_no_op() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(10)).unwrap();
        let written = store
            .update_status(&key("a"), status_update(), Precondition::default(), now(20))
            .unwrap();
        let stream = store.watch(KIND, written);
        let bookmark = stream.try_recv().unwrap();

        // ACT
        let again = store
            .update_status(&key("a"), status_update(), Precondition::default(), now(30))
            .unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();
        let next = stream.try_recv();

        // ASSERT
        assert_eq!(again, written);
        assert_eq!(again, ResourceVersion::new(2));
        assert_eq!(view.meta().resource_version, written);
        assert_eq!(view.meta().updated_at, now(20));
        assert!(matches!(
            bookmark,
            WatchEvent::Bookmark(version) if version == written
        ));
        assert_eq!(next.unwrap_err(), TryRecvError::Empty);
    }

    #[test]
    fn same_status_with_newer_observed_generation_is_written() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        store
            .update_status(&key("a"), status_update(), Precondition::default(), now(20))
            .unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];
        let applied = store.apply(&changed, now(30)).unwrap();
        let stream = store.watch(KIND, applied.resource_version);
        let bookmark = stream.try_recv().unwrap();

        // ACT
        let version = store
            .update_status(
                &key("a"),
                StatusUpdate::new(Generation::new(2), TestStatus { ready: true }),
                Precondition::default(),
                now(40),
            )
            .unwrap();
        let view = store.get(&key("a")).unwrap().unwrap();
        let event = stream.try_recv().unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(4));
        assert_eq!(view.meta().observed_generation, Generation::new(2));
        assert_eq!(view.meta().resource_version, version);
        assert!(view.status().downcast_ref::<TestStatus>().unwrap().ready);
        assert!(matches!(
            event,
            WatchEvent::Modified { new } if new.meta().resource_version == version
        ));
        assert!(matches!(
            bookmark,
            WatchEvent::Bookmark(version) if version == applied.resource_version
        ));
    }

    #[test]
    fn stale_status_write_is_rejected() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];
        store.apply(&changed, now(20)).unwrap();
        store
            .update_status(
                &key("a"),
                StatusUpdate::new(Generation::new(2), TestStatus { ready: true }),
                Precondition::default(),
                now(30),
            )
            .unwrap();
        let changed_again = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 3 },
        )];
        store.apply(&changed_again, now(35)).unwrap();
        let before = store.get(&key("a")).unwrap().unwrap();

        // ACT
        let rejected = store.update_status(
            &key("a"),
            StatusUpdate::new(Generation::new(1), TestStatus { ready: false }),
            Precondition::default(),
            now(40),
        );
        let after_rejected = store.get(&key("a")).unwrap().unwrap();
        let accepted = store.update_status(
            &key("a"),
            StatusUpdate::new(Generation::new(2), TestStatus { ready: false }),
            Precondition::default(),
            now(50),
        );
        let after_accepted = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(
            single_invalid(rejected.expect_err("invalid")),
            ValidationError::new(
                FieldPath::new("observed_generation"),
                Reason::new("StaleObservedGeneration"),
            )
        );
        assert_eq!(
            after_rejected.meta().resource_version,
            before.meta().resource_version
        );
        assert_eq!(
            after_rejected.meta().observed_generation,
            Generation::new(2)
        );
        assert_eq!(after_rejected.meta().updated_at, before.meta().updated_at);
        assert!(
            after_rejected
                .status()
                .downcast_ref::<TestStatus>()
                .unwrap()
                .ready
        );
        assert_eq!(accepted, Ok(ResourceVersion::new(5)));
        assert!(
            !after_accepted
                .status()
                .downcast_ref::<TestStatus>()
                .unwrap()
                .ready
        );
    }

    #[test]
    fn apply_rejects_a_spec_change_on_a_terminating_resource() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let created = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        store.apply(&created, now(10)).unwrap();
        store
            .add_finalizer(&key("a"), "muak.dev/f", Precondition::default(), now(20))
            .unwrap();
        store
            .delete(&key("a"), Precondition::default(), now(30))
            .unwrap();
        let before = store.get(&key("a")).unwrap().unwrap();
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        let rejected = store.apply(&changed, now(40));
        let after_rejected = store.get(&key("a")).unwrap().unwrap();
        let unchanged = store.apply(&created, now(50)).unwrap();
        let after_unchanged = store.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(
            rejected,
            Err(StoreError::Conflict {
                uid: before.meta().uid,
                resource_version: before.meta().resource_version,
            })
        );
        assert_eq!(
            after_rejected
                .spec()
                .downcast_ref::<TestSpec>()
                .unwrap()
                .value,
            before.spec().downcast_ref::<TestSpec>().unwrap().value
        );
        assert_eq!(after_rejected.meta().generation, before.meta().generation);
        assert_eq!(after_rejected.meta().generation.get(), 1);
        assert_eq!(unchanged.updated, Vec::new());
        assert_eq!(after_unchanged.meta().generation, before.meta().generation);
    }
}
