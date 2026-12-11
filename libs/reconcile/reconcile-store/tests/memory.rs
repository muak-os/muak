//! Behaviour tests for the in-memory store.

pub mod common;

#[cfg(test)]
mod tests {
    use reconcile_core::key::{ApiVersion, Kind};
    use reconcile_core::meta::{Generation, ResourceVersion, Uid};
    use reconcile_store::document::Document;
    use reconcile_store::errors::StoreError;
    use reconcile_store::events::WatchEvent;
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{Precondition, Selector, Store as _};
    use reconcile_store::updates::StatusUpdate;

    use super::common::{
        API_VERSION, KIND, NO_STATUS_KIND, NoStatusSpec, NoStatusStatus, TestSpec, TestStatus, key,
        no_status_key, now, registry,
    };

    fn status_update() -> StatusUpdate {
        StatusUpdate::new(Generation::new(1), TestStatus { ready: true })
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
        assert_eq!(result.generation, 1);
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
        let Err(StoreError::Invalid { field, reason }) = result else {
            panic!("expected an invalid error");
        };
        assert_eq!(field.as_str(), "value");
        assert_eq!(reason.as_str(), "Zero");
        assert!(store.get(&key("good")).unwrap().is_none());
        assert!(store.get(&key("bad")).unwrap().is_none());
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
        let Err(StoreError::Invalid { field, reason }) = unknown else {
            panic!("expected an invalid error");
        };
        assert_eq!(field.as_str(), "kind");
        assert_eq!(reason.as_str(), "UnknownKind");
        let Err(StoreError::Invalid { field, reason }) = api else {
            panic!("expected an invalid error");
        };
        assert_eq!(field.as_str(), "api_version");
        assert_eq!(reason.as_str(), "UnknownApiVersion");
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
        assert_eq!(status_wrong_uid, Err(StoreError::Conflict));
        assert_eq!(status_stale, Err(StoreError::Conflict));
        assert_eq!(delete_wrong_uid, Err(StoreError::Conflict));
        assert_eq!(delete_stale, Err(StoreError::Conflict));
        assert_eq!(add_wrong_uid, Err(StoreError::Conflict));
        assert_eq!(add_stale, Err(StoreError::Conflict));
        assert_eq!(remove_wrong_uid, Err(StoreError::Conflict));
        assert_eq!(remove_stale, Err(StoreError::Conflict));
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
        assert_eq!(blocked, Err(StoreError::Conflict));
        assert_eq!(removed, ResourceVersion::new(4));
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
        let changed = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 2 },
        )];

        // ACT
        store.apply(&changed, now(20)).unwrap();

        // ASSERT
        let WatchEvent::Modified { old, new } = stream.try_recv().unwrap() else {
            panic!("expected a modified event");
        };
        assert_eq!(old.spec().downcast_ref::<TestSpec>().unwrap().value, 1);
        assert_eq!(new.spec().downcast_ref::<TestSpec>().unwrap().value, 2);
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
        let WatchEvent::Modified { new, .. } = stream.try_recv().unwrap() else {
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
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(2)
        ));
        assert_eq!(listed.len(), 2);
        assert_eq!(other.len(), 0);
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
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1026)
        ));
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

        // ACT
        let ninth = store.add_finalizer(&key("a"), "f8", Precondition::default(), now(30));

        // ASSERT
        assert_eq!(ninth, Err(StoreError::Conflict));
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
        assert_eq!(result.generation, 3);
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
        let Err(StoreError::Invalid { field, reason }) = update else {
            panic!("expected an invalid error");
        };
        assert_eq!(field.as_str(), "status");
        assert_eq!(reason.as_str(), "NoStatusSubresource");
    }
}
