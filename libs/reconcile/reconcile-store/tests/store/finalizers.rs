#[cfg(test)]
mod tests {
    use reconcile_core::meta::{ResourceVersion, Timestamp, Uid};
    use reconcile_store::events::WatchEvent;
    use reconcile_store::failure::{PersistError, StoreError};
    use serde_json::{Value, json};

    use crate::common::{
        LINK_API, apply_now, delete_now, drain_feed, finalizers_now, invalid_pairs, link_doc,
        link_target, name, new_store, precondition,
    };

    #[test]
    fn adds_finalizers_preserving_order_and_bumping_version() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);

        // ACT
        let result = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("zeta"), String::from("alpha")],
            20,
        )
        .unwrap();

        // ASSERT
        assert_eq!(result.resource_version, ResourceVersion::new(2));
        assert!(!result.deleted);
        assert_eq!(result.key.name, key_name);
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(2));
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(20));
        assert_eq!(
            view.resource.meta.finalizers,
            vec![String::from("zeta"), String::from("alpha")]
        );
        let events = drain_feed(&mut feed);
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], WatchEvent::Modified(_)));
    }

    #[test]
    fn finalizer_update_persists_updated_entry_and_version() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let finalizers = vec![String::from("zeta"), String::from("alpha")];
        let mut persisted = None;
        let mut persist = |snapshot: &Value| -> Result<(), PersistError> {
            persisted = Some(snapshot.clone());
            Ok(())
        };

        // ACT
        let result = store
            .update_finalizers(
                link_target(&key_name),
                precondition(None, None),
                finalizers.clone(),
                Timestamp::new(20),
                &mut persist,
            )
            .unwrap();

        // ASSERT
        assert_eq!(result.resource_version, ResourceVersion::new(2));
        assert!(!result.deleted);
        let snapshot = persisted.unwrap();
        assert_eq!(snapshot["resource_version"].as_u64(), Some(2));
        let entry = &snapshot["resource"][0];
        assert_eq!(entry["name"].as_str(), Some("link0"));
        assert_eq!(entry["resource_version"].as_u64(), Some(2));
        assert_eq!(entry["updated_at"].as_u64(), Some(20));
        assert_eq!(entry["finalizers"], json!(finalizers));
    }

    #[test]
    fn delete_persists_planned_removal_and_terminating_entry() {
        // ARRANGE
        let key_name = name("link0");
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let mut removed = None;
        let mut remove_persist = |snapshot: &Value| -> Result<(), PersistError> {
            removed = Some(snapshot.clone());
            Ok(())
        };
        let mut terminating_store = new_store();
        apply_now(&mut terminating_store, &[link_doc("link0")], 10).unwrap();
        finalizers_now(
            &mut terminating_store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("reconcile.dev/link")],
            20,
        )
        .unwrap();
        let mut terminating = None;
        let mut terminate_persist = |snapshot: &Value| -> Result<(), PersistError> {
            terminating = Some(snapshot.clone());
            Ok(())
        };

        // ACT
        let immediate = store
            .delete(
                link_target(&key_name),
                precondition(None, None),
                Timestamp::new(20),
                &mut remove_persist,
            )
            .unwrap();
        let marked = terminating_store
            .delete(
                link_target(&key_name),
                precondition(None, None),
                Timestamp::new(30),
                &mut terminate_persist,
            )
            .unwrap();

        // ASSERT
        assert!(immediate.deleted);
        assert_eq!(immediate.resource_version, ResourceVersion::new(2));
        let snapshot = removed.unwrap();
        assert_eq!(snapshot["resource_version"].as_u64(), Some(2));
        assert_eq!(snapshot["resource"], json!([]));
        assert!(!marked.deleted);
        assert_eq!(marked.resource_version, ResourceVersion::new(3));
        let snapshot = terminating.unwrap();
        assert_eq!(snapshot["resource_version"].as_u64(), Some(3));
        let entry = &snapshot["resource"][0];
        assert_eq!(entry["name"].as_str(), Some("link0"));
        assert_eq!(entry["resource_version"].as_u64(), Some(3));
        assert_eq!(entry["updated_at"].as_u64(), Some(30));
        assert_eq!(entry["deletion_timestamp"].as_u64(), Some(30));
        assert_eq!(entry["finalizers"], json!(["reconcile.dev/link"]));
    }

    #[test]
    fn unchanged_finalizers_skip_persistence_and_events() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let finalizers = vec![String::from("reconcile.dev/link")];
        finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            finalizers.clone(),
            20,
        )
        .unwrap();
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);
        let mut persist_calls = 0_u64;
        let mut persist = |_: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            Ok(())
        };

        // ACT
        let result = store
            .update_finalizers(
                link_target(&key_name),
                precondition(None, None),
                finalizers,
                Timestamp::new(30),
                &mut persist,
            )
            .unwrap();

        // ASSERT
        assert_eq!(result.resource_version, ResourceVersion::new(2));
        assert!(!result.deleted);
        assert_eq!(persist_calls, 0);
        assert_eq!(drain_feed(&mut feed), Vec::new());
        assert_eq!(
            store
                .get(LINK_API, "links", &key_name)
                .unwrap()
                .resource
                .meta
                .updated_at,
            Timestamp::new(20)
        );
    }

    #[test]
    fn removes_finalizer_and_bumps_version() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("a"), String::from("b")],
            20,
        )
        .unwrap();

        // ACT
        let result = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("b")],
            30,
        )
        .unwrap();

        // ASSERT
        assert_eq!(result.resource_version, ResourceVersion::new(3));
        assert!(!result.deleted);
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.finalizers, vec![String::from("b")]);
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(3));
    }

    #[test]
    fn invalid_finalizer_lists_are_rejected() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let too_many: Vec<String> = (0_usize..9_usize)
            .map(|index| format!("f{index}"))
            .collect();

        // ACT
        let empty_error = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("a"), String::new()],
            20,
        )
        .unwrap_err();
        let duplicate_error = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("a"), String::from("a")],
            20,
        )
        .unwrap_err();
        let many_error = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            too_many,
            20,
        )
        .unwrap_err();

        // ASSERT
        assert_eq!(
            invalid_pairs(empty_error),
            vec![(String::from("finalizers[1]"), String::from("empty"))]
        );
        assert_eq!(
            invalid_pairs(duplicate_error),
            vec![(String::from("finalizers[1]"), String::from("duplicate"))]
        );
        assert_eq!(
            invalid_pairs(many_error),
            vec![(String::from("finalizers"), String::from("too many"))]
        );
        assert_eq!(store.resource_version(), ResourceVersion::new(1));
        assert_eq!(
            store
                .get(LINK_API, "links", &key_name)
                .unwrap()
                .resource
                .meta
                .finalizers,
            Vec::<String>::new()
        );
    }

    #[test]
    fn eight_finalizers_are_accepted_at_the_limit() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let finalizers: Vec<String> = (0_usize..8_usize)
            .map(|index| format!("f{index}"))
            .collect();

        // ACT
        let result = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            finalizers.clone(),
            20,
        )
        .unwrap();

        // ASSERT
        assert_eq!(result.resource_version, ResourceVersion::new(2));
        assert!(!result.deleted);
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.finalizers, finalizers);
    }

    #[test]
    fn precondition_conflicts_and_not_found_errors() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let missing = name("missing");

        // ACT
        let wrong_uid = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(Some(2), None),
            vec![String::from("a")],
            20,
        )
        .unwrap_err();
        let wrong_version = delete_now(
            &mut store,
            link_target(&key_name),
            precondition(None, Some(2)),
            20,
        )
        .unwrap_err();
        let missing_finalizer = finalizers_now(
            &mut store,
            link_target(&missing),
            precondition(None, None),
            vec![String::from("a")],
            20,
        )
        .unwrap_err();
        let missing_delete = delete_now(
            &mut store,
            link_target(&missing),
            precondition(None, None),
            20,
        )
        .unwrap_err();

        // ASSERT
        let expected = StoreError::Conflict {
            uid: Uid::new(1),
            resource_version: ResourceVersion::new(1),
        };
        assert_eq!(wrong_uid, expected);
        assert_eq!(wrong_version, expected);
        assert_eq!(missing_finalizer, StoreError::NotFound);
        assert_eq!(missing_delete, StoreError::NotFound);
    }

    #[test]
    fn delete_without_finalizers_removes_immediately_and_emits_deleted() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);

        // ACT
        let result = delete_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            50,
        )
        .unwrap();

        // ASSERT
        assert!(result.deleted);
        assert_eq!(result.resource_version, ResourceVersion::new(2));
        assert_eq!(
            store.get(LINK_API, "links", &key_name).unwrap_err(),
            StoreError::NotFound
        );
        assert_eq!(store.resource_version(), ResourceVersion::new(2));
        assert_eq!(store.snapshot()["resource"], json!([]));
        let events = drain_feed(&mut feed);
        assert_eq!(events.len(), 1);
        let WatchEvent::Deleted(ref snapshot) = events[0] else {
            panic!("expected deleted event");
        };
        assert_eq!(snapshot.key.name, key_name);
        assert_eq!(snapshot.meta().resource_version, ResourceVersion::new(2));
        assert_eq!(snapshot.meta().updated_at, Timestamp::new(50));
        assert!(snapshot.meta().deletion_timestamp.is_none());
        assert_eq!(snapshot.meta().generation.get(), 1);
    }

    #[test]
    fn delete_with_finalizers_sets_timestamp_and_is_idempotent() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("reconcile.dev/link")],
            20,
        )
        .unwrap();
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);
        let mut persist_calls = 0_u64;
        let mut persist = |_: &Value| -> Result<(), PersistError> {
            persist_calls += 1;
            Ok(())
        };

        // ACT
        let first = delete_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            30,
        )
        .unwrap();
        let second = store
            .delete(
                link_target(&key_name),
                precondition(Some(1), Some(3)),
                Timestamp::new(40),
                &mut persist,
            )
            .unwrap();

        // ASSERT
        assert!(!first.deleted);
        assert_eq!(first.resource_version, ResourceVersion::new(3));
        assert!(!second.deleted);
        assert_eq!(second.resource_version, ResourceVersion::new(3));
        assert_eq!(persist_calls, 0);
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(3));
        assert_eq!(
            view.resource.meta.deletion_timestamp,
            Some(Timestamp::new(30))
        );
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(30));
        assert_eq!(view.resource.meta.generation.get(), 1);
        let events = drain_feed(&mut feed);
        assert_eq!(events.len(), 1);
        let WatchEvent::Modified(ref snapshot) = events[0] else {
            panic!("expected modified event");
        };
        assert_eq!(snapshot.meta().deletion_timestamp, Some(Timestamp::new(30)));
    }

    #[test]
    fn clearing_finalizers_removes_terminating_resource() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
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
            30,
        )
        .unwrap();
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(3))
            .unwrap();
        drain_feed(&mut feed);

        // ACT
        let removed = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            Vec::new(),
            50,
        )
        .unwrap();

        // ASSERT
        assert!(removed.deleted);
        assert_eq!(removed.resource_version, ResourceVersion::new(4));
        assert_eq!(
            store.get(LINK_API, "links", &key_name).unwrap_err(),
            StoreError::NotFound
        );
        let events = drain_feed(&mut feed);
        assert_eq!(events.len(), 1);
        let WatchEvent::Deleted(ref snapshot) = events[0] else {
            panic!("expected deleted event");
        };
        assert_eq!(snapshot.meta().resource_version, ResourceVersion::new(4));
        assert_eq!(snapshot.meta().deletion_timestamp, Some(Timestamp::new(30)));
        assert_eq!(snapshot.meta().finalizers, Vec::<String>::new());
        assert_eq!(snapshot.meta().generation.get(), 1);
    }

    #[test]
    fn terminating_resource_stays_until_finalizer_list_empties() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("a")],
            20,
        )
        .unwrap();
        delete_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            30,
        )
        .unwrap();

        // ACT
        let added = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("a"), String::from("b")],
            40,
        )
        .unwrap();
        let partial = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            vec![String::from("b")],
            50,
        )
        .unwrap();
        let emptied = finalizers_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            Vec::new(),
            60,
        )
        .unwrap();

        // ASSERT
        assert!(!added.deleted);
        assert!(!partial.deleted);
        assert!(emptied.deleted);
        assert_eq!(
            store.get(LINK_API, "links", &key_name).unwrap_err(),
            StoreError::NotFound
        );
        assert_eq!(store.resource_version(), ResourceVersion::new(6));
    }

    #[test]
    fn persistence_failure_rolls_back_finalizer_and_delete_changes() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let mut persist =
            |_: &Value| -> Result<(), PersistError> { Err(PersistError::new("disk full")) };

        // ACT
        let finalizer_error = store
            .update_finalizers(
                link_target(&key_name),
                precondition(None, None),
                vec![String::from("a")],
                Timestamp::new(20),
                &mut persist,
            )
            .unwrap_err();
        let delete_error = store
            .delete(
                link_target(&key_name),
                precondition(None, None),
                Timestamp::new(30),
                &mut persist,
            )
            .unwrap_err();

        // ASSERT
        assert_eq!(
            finalizer_error,
            StoreError::Persistence(PersistError::new("disk full"))
        );
        assert_eq!(
            delete_error,
            StoreError::Persistence(PersistError::new("disk full"))
        );
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(1));
        assert_eq!(view.resource.meta.finalizers, Vec::<String>::new());
        assert!(view.resource.meta.deletion_timestamp.is_none());
        assert_eq!(store.resource_version(), ResourceVersion::new(1));
    }
}
