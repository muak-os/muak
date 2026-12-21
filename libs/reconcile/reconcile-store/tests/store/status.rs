#[cfg(test)]
mod tests {
    use reconcile_core::meta::{ResourceVersion, Timestamp, Uid};
    use reconcile_store::events::WatchEvent;
    use reconcile_store::failure::{PersistError, StoreError};
    use reconcile_store::types::ResourceTarget;
    use serde_json::{Value, json};

    use crate::common::{
        LINK_API, PLAIN_API, apply_now, condition, drain_feed, finalizers_now, invalid_pairs,
        link_doc, link_target, name, new_store, plain_doc, plain_target, precondition,
        status_conditions, status_now, status_ready,
    };

    #[test]
    fn updates_status_bumps_version_and_observed_generation() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);

        // ACT
        let version = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status_ready(true),
            20,
        )
        .unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(2));
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.generation.get(), 1);
        assert_eq!(view.resource.meta.observed_generation.get(), 1);
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(2));
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(20));
        assert_eq!(view.resource.status, Some(status_ready(true)));
        let events = drain_feed(&mut feed);
        assert_eq!(events.len(), 1);
        let WatchEvent::Modified(ref snapshot) = events[0] else {
            panic!("expected modified event");
        };
        assert_eq!(snapshot.meta().resource_version, ResourceVersion::new(2));
        assert_eq!(snapshot.meta().observed_generation.get(), 1);
    }

    #[test]
    fn status_update_persists_updated_entry_and_version() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let mut persisted = None;
        let mut persist = |snapshot: &Value| -> Result<(), PersistError> {
            persisted = Some(snapshot.clone());
            Ok(())
        };

        // ACT
        let version = store
            .update_status(
                link_target(&key_name),
                precondition(None, None),
                reconcile_core::meta::Generation::new(1),
                &status_ready(true),
                Timestamp::new(20),
                &mut persist,
            )
            .unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(2));
        let snapshot = persisted.unwrap();
        assert_eq!(snapshot["resource_version"].as_u64(), Some(2));
        let entry = &snapshot["resource"][0];
        assert_eq!(entry["name"].as_str(), Some("link0"));
        assert_eq!(entry["resource_version"].as_u64(), Some(2));
        assert_eq!(entry["observed_generation"].as_u64(), Some(1));
        assert_eq!(entry["updated_at"].as_u64(), Some(20));
        assert_eq!(entry["status"], status_ready(true));
    }

    #[test]
    fn identical_status_and_observed_generation_is_noop() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status_ready(true),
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
        let version = store
            .update_status(
                link_target(&key_name),
                precondition(None, None),
                reconcile_core::meta::Generation::new(1),
                &status_ready(true),
                Timestamp::new(30),
                &mut persist,
            )
            .unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(2));
        assert_eq!(persist_calls, 0);
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(2));
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(20));
        assert_eq!(drain_feed(&mut feed), Vec::new());
    }

    #[test]
    fn changed_status_bumps_version_and_stale_observed_is_rejected() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status_ready(true),
            20,
        )
        .unwrap();

        // ACT
        let status_change = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status_ready(false),
            30,
        )
        .unwrap();
        let stale = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            0,
            &status_ready(false),
            40,
        )
        .unwrap_err();

        // ASSERT
        assert_eq!(status_change, ResourceVersion::new(3));
        assert_eq!(
            stale,
            StoreError::StaleObservedGeneration {
                stored: reconcile_core::meta::Generation::new(1),
                requested: reconcile_core::meta::Generation::new(0),
            }
        );
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(3));
        assert_eq!(view.resource.meta.observed_generation.get(), 1);
        assert_eq!(view.resource.status, Some(status_ready(false)));
    }

    #[test]
    fn observed_generation_increase_with_same_status_bumps_version() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        apply_now(
            &mut store,
            &[crate::common::link_doc_spec(
                "link0",
                crate::common::link_spec_up(true),
            )],
            15,
        )
        .unwrap();
        let key_name = name("link0");
        status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status_ready(true),
            20,
        )
        .unwrap();

        // ACT
        let version = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            2,
            &status_ready(true),
            30,
        )
        .unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(4));
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.observed_generation.get(), 2);
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(30));
    }

    #[test]
    fn observed_generation_must_not_be_stale_or_ahead() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            0,
            &status_ready(true),
            15,
        )
        .unwrap();
        status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status_ready(true),
            20,
        )
        .unwrap();

        // ACT
        let stale = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            0,
            &status_ready(false),
            30,
        )
        .unwrap_err();
        let ahead = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            2,
            &status_ready(false),
            30,
        )
        .unwrap_err();

        // ASSERT
        assert_eq!(
            stale,
            StoreError::StaleObservedGeneration {
                stored: reconcile_core::meta::Generation::new(1),
                requested: reconcile_core::meta::Generation::new(0),
            }
        );
        assert_eq!(
            ahead,
            StoreError::AheadOfGeneration {
                generation: reconcile_core::meta::Generation::new(1),
                requested: reconcile_core::meta::Generation::new(2),
            }
        );
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(3));
        assert_eq!(view.resource.status, Some(status_ready(true)));
    }

    #[test]
    fn kind_without_status_rejects_update() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[plain_doc("plain0")], 10).unwrap();
        let key_name = name("plain0");
        let empty = json!({});

        // ACT
        let error = status_now(
            &mut store,
            plain_target(&key_name),
            precondition(None, None),
            1,
            &empty,
            20,
        )
        .unwrap_err();

        // ASSERT
        assert_eq!(error, StoreError::NoStatusSubresource);
        assert_eq!(store.resource_version(), ResourceVersion::new(1));
        assert_eq!(
            store
                .get(PLAIN_API, "plains", &key_name)
                .unwrap()
                .resource
                .status,
            None
        );
    }

    #[test]
    fn status_schema_validation_and_condition_uniqueness() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let bad_ready = json!({"ready": "yes"});
        let duplicate_conditions =
            status_conditions(&[condition("Ready", "True"), condition("Ready", "False")]);

        // ACT
        let type_error = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &bad_ready,
            20,
        )
        .unwrap_err();
        let duplicate_error = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &duplicate_conditions,
            20,
        )
        .unwrap_err();

        // ASSERT
        assert_eq!(
            invalid_pairs(type_error),
            vec![(String::from("ready"), String::from("expected a boolean"))]
        );
        assert_eq!(
            invalid_pairs(duplicate_error),
            vec![(
                String::from("conditions"),
                String::from("duplicate condition type")
            )]
        );
        assert_eq!(store.resource_version(), ResourceVersion::new(1));
    }

    #[test]
    fn accepts_valid_conditions_status() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let status =
            status_conditions(&[condition("Ready", "True"), condition("Observed", "Unknown")]);

        // ACT
        let version = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status,
            20,
        )
        .unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(2));
        assert_eq!(
            store
                .get(LINK_API, "links", &key_name)
                .unwrap()
                .resource
                .status,
            Some(status)
        );
    }

    #[test]
    fn precondition_conflicts_report_current_identity() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");

        // ACT
        let wrong_uid = status_now(
            &mut store,
            link_target(&key_name),
            precondition(Some(2), None),
            1,
            &status_ready(true),
            20,
        )
        .unwrap_err();
        let wrong_version = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, Some(9)),
            1,
            &status_ready(true),
            20,
        )
        .unwrap_err();
        let matching = status_now(
            &mut store,
            link_target(&key_name),
            precondition(Some(1), Some(1)),
            1,
            &status_ready(true),
            20,
        )
        .unwrap();

        // ASSERT
        let expected = StoreError::Conflict {
            uid: Uid::new(1),
            resource_version: ResourceVersion::new(1),
        };
        assert_eq!(wrong_uid, expected);
        assert_eq!(wrong_version, expected);
        assert_eq!(matching, ResourceVersion::new(2));
    }

    #[test]
    fn status_update_preserves_spec_and_lifecycle_metadata() {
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
        crate::common::delete_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            30,
        )
        .unwrap();
        let spec_before = store
            .get(LINK_API, "links", &key_name)
            .unwrap()
            .resource
            .spec
            .clone();

        // ACT
        let version = status_now(
            &mut store,
            link_target(&key_name),
            precondition(None, None),
            1,
            &status_ready(true),
            40,
        )
        .unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(4));
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.spec, spec_before);
        assert_eq!(view.resource.meta.generation.get(), 1);
        assert_eq!(
            view.resource.meta.finalizers,
            vec![String::from("reconcile.dev/link")]
        );
        assert_eq!(
            view.resource.meta.deletion_timestamp,
            Some(Timestamp::new(30))
        );
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(40));
        assert_eq!(view.resource.status, Some(status_ready(true)));
    }

    #[test]
    fn reports_not_found_and_unknown_kind_or_version() {
        // ARRANGE
        let mut store = new_store();
        let missing = name("missing");
        let unknown_target = ResourceTarget::new(LINK_API, "Missing", &missing);
        let unknown_version_target =
            ResourceTarget::new("missing.reconcile.dev/v1", "Link", &missing);

        // ACT
        let not_found = status_now(
            &mut store,
            link_target(&missing),
            precondition(None, None),
            1,
            &status_ready(true),
            10,
        )
        .unwrap_err();
        let unknown_kind = status_now(
            &mut store,
            unknown_target,
            precondition(None, None),
            1,
            &status_ready(true),
            10,
        )
        .unwrap_err();
        let unknown_version = status_now(
            &mut store,
            unknown_version_target,
            precondition(None, None),
            1,
            &status_ready(true),
            10,
        )
        .unwrap_err();

        // ASSERT
        assert_eq!(not_found, StoreError::NotFound);
        assert_eq!(
            unknown_kind,
            StoreError::UnknownKind {
                api_version: String::from(LINK_API),
                kind: String::from("Missing"),
            }
        );
        assert_eq!(
            unknown_version,
            StoreError::UnknownApiVersion {
                api_version: String::from("missing.reconcile.dev/v1"),
            }
        );
    }

    #[test]
    fn persistence_failure_rolls_back_status_update() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("link0")], 10).unwrap();
        let key_name = name("link0");
        let mut persist =
            |_: &Value| -> Result<(), PersistError> { Err(PersistError::new("disk full")) };

        // ACT
        let error = store
            .update_status(
                link_target(&key_name),
                precondition(None, None),
                reconcile_core::meta::Generation::new(1),
                &status_ready(true),
                Timestamp::new(20),
                &mut persist,
            )
            .unwrap_err();

        // ASSERT
        assert_eq!(
            error,
            StoreError::Persistence(PersistError::new("disk full"))
        );
        assert_eq!(store.resource_version(), ResourceVersion::new(1));
        let view = store.get(LINK_API, "links", &key_name).unwrap();
        assert_eq!(view.resource.meta.resource_version, ResourceVersion::new(1));
        assert_eq!(view.resource.meta.observed_generation.get(), 0);
        assert_eq!(view.resource.meta.updated_at, Timestamp::new(10));
        assert_eq!(view.resource.status, Some(json!({})));
    }
}
