//! Resource service integration tests.

#[cfg(test)]
mod tests {
    use core::any::{Any, TypeId};

    use reconcile_api::api::{ResourceService, StoreService};
    use reconcile_api::errors::ApiError;
    use reconcile_core::any::Factory;
    use reconcile_core::definition::{Definition, ValidationContext, ValidationError};
    use reconcile_core::impl_any_resource;
    use reconcile_core::key::{ApiVersion, DEFAULT_NAMESPACE, Key, Kind, Name};
    use reconcile_core::meta::{Generation, Meta, ResourceVersion, Timestamp};
    use reconcile_core::registry::Registry;
    use reconcile_core::resource::Resource;
    use reconcile_core::text::{FieldPath, Reason};
    use reconcile_store::document::Document;
    use reconcile_store::events::WatchEvent;
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{Precondition, Selector};
    use reconcile_store::updates::StatusUpdate;

    const API_VERSION: ApiVersion = ApiVersion::new("muak.dev/v1");
    const KIND: Kind = Kind::new("Test");
    const FINALIZER: &str = "muak.dev/test";

    const TEST_DEFINITION: Definition = Definition {
        api_version: API_VERSION,
        kind: KIND,
        plural: "tests",
        singular: "test",
        short_names: &["ts"],
        spec_type: TypeId::of::<TestSpec>(),
        status_type: TypeId::of::<TestStatus>(),
        make: <TestResource as Factory>::make,
        set_spec: <TestResource as Factory>::set_spec,
        set_status: <TestResource as Factory>::set_status,
        validate,
        print_columns: &[],
        status: true,
        deprecated: false,
    };

    static DEFINITIONS: [Definition; 1] = [TEST_DEFINITION];

    #[derive(Clone, Debug, Default, PartialEq)]
    struct TestSpec {
        value: u32,
    }

    #[derive(Clone, Debug, Default)]
    struct TestStatus {
        ready: bool,
    }

    #[derive(Clone)]
    struct TestResource {
        meta: Meta,
        spec: TestSpec,
        status: TestStatus,
    }

    impl Resource for TestResource {
        const KIND: Kind = KIND;

        type Spec = TestSpec;
        type Status = TestStatus;

        fn meta(&self) -> &Meta {
            &self.meta
        }

        fn meta_mut(&mut self) -> &mut Meta {
            &mut self.meta
        }

        fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
            Self { meta, spec, status }
        }

        fn spec(&self) -> &Self::Spec {
            &self.spec
        }

        fn spec_mut(&mut self) -> &mut Self::Spec {
            &mut self.spec
        }

        fn status(&self) -> &Self::Status {
            &self.status
        }

        fn status_mut(&mut self) -> &mut Self::Status {
            &mut self.status
        }
    }

    impl_any_resource!(TestResource);

    fn registry() -> Registry {
        Registry::new(&DEFINITIONS)
    }

    fn key(name: &str) -> Key {
        Key::new(DEFAULT_NAMESPACE, KIND, Name::new(name).unwrap())
    }

    fn now(milliseconds: u64) -> Timestamp {
        Timestamp::new(milliseconds)
    }

    fn document(name: &str, value: u32) -> Document {
        Document::new(
            API_VERSION,
            KIND,
            Name::new(name).unwrap(),
            TestSpec { value },
        )
    }

    fn service() -> StoreService<MemoryStore> {
        StoreService::new(MemoryStore::new(registry()))
    }

    fn validate(spec: &dyn Any, _context: &ValidationContext) -> Result<(), ValidationError> {
        let spec = spec.downcast_ref::<TestSpec>().ok_or_else(|| {
            ValidationError::new(FieldPath::new("spec"), Reason::new("TypeMismatch"))
        })?;

        if spec.value == 0 {
            return Err(ValidationError::new(
                FieldPath::new("value"),
                Reason::new("Zero"),
            ));
        }

        Ok(())
    }

    #[test]
    fn apply_creates_a_resource_that_get_returns() {
        // ARRANGE
        let service = service();
        let documents = [document("a", 1)];

        // ACT
        let result = service.apply(&documents, now(10)).unwrap();
        let view = service.get(&key("a")).unwrap();

        // ASSERT
        assert_eq!(result.created, vec![key("a")]);
        assert_eq!(result.generation, 1);
        assert_eq!(view.key(), &key("a"));
        assert_eq!(view.meta().generation.get(), 1);
        assert_eq!(view.meta().resource_version.get(), 1);
        assert_eq!(view.spec().downcast_ref::<TestSpec>().unwrap().value, 1);
    }

    #[test]
    fn list_returns_every_resource_of_the_kind() {
        // ARRANGE
        let service = service();
        service
            .apply(&[document("a", 1), document("b", 2)], now(10))
            .unwrap();

        // ACT
        let views = service.list(KIND, &Selector::all()).unwrap();

        // ASSERT
        let names: Vec<&str> = views.iter().map(|view| view.key().name.as_str()).collect();
        assert_eq!(names, vec!["a", "b"]);
    }

    #[test]
    fn update_status_writes_status_and_observed_generation() {
        // ARRANGE
        let service = service();
        service.apply(&[document("a", 1)], now(10)).unwrap();
        let update = StatusUpdate::new(Generation::new(1), TestStatus { ready: true });

        // ACT
        let version = service
            .update_status(&key("a"), update, Precondition::default(), now(20))
            .unwrap();
        let view = service.get(&key("a")).unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(2));
        assert_eq!(view.meta().resource_version.get(), 2);
        assert_eq!(view.meta().generation.get(), 1);
        assert_eq!(view.meta().observed_generation.get(), 1);
        assert!(view.status().downcast_ref::<TestStatus>().unwrap().ready);
    }

    #[test]
    fn delete_removes_the_resource() {
        // ARRANGE
        let service = service();
        service.apply(&[document("a", 1)], now(10)).unwrap();

        // ACT
        service
            .delete(&key("a"), Precondition::default(), now(20))
            .unwrap();
        let view = service.get(&key("a"));

        // ASSERT
        assert_eq!(view.unwrap_err(), ApiError::NotFound);
    }

    #[test]
    fn get_missing_resource_is_not_found() {
        // ARRANGE
        let service = service();

        // ACT
        let result = service.get(&key("missing"));

        // ASSERT
        assert_eq!(result.unwrap_err(), ApiError::NotFound);
    }

    #[test]
    fn delete_missing_resource_is_not_found() {
        // ARRANGE
        let service = service();

        // ACT
        let result = service.delete(&key("missing"), Precondition::default(), now(10));

        // ASSERT
        assert_eq!(result.unwrap_err(), ApiError::NotFound);
    }

    #[test]
    fn stale_precondition_conflicts() {
        // ARRANGE
        let service = service();
        service.apply(&[document("a", 1)], now(10)).unwrap();
        let stale = Precondition {
            uid: None,
            resource_version: Some(ResourceVersion::new(99)),
        };

        // ACT
        let result = service.delete(&key("a"), stale, now(20));

        // ASSERT
        assert_eq!(result.unwrap_err(), ApiError::Conflict);
    }

    #[test]
    fn duplicate_apply_is_invalid() {
        // ARRANGE
        let service = service();
        let documents = [document("a", 1), document("a", 2)];

        // ACT
        let result = service.apply(&documents, now(10));

        // ASSERT
        assert_eq!(
            result.unwrap_err(),
            ApiError::Invalid {
                field: FieldPath::new("name"),
                reason: Reason::new("Duplicate"),
            }
        );
    }

    #[test]
    fn zero_value_apply_is_invalid() {
        // ARRANGE
        let service = service();
        let documents = [document("a", 0)];

        // ACT
        let result = service.apply(&documents, now(10));

        // ASSERT
        assert_eq!(
            result.unwrap_err(),
            ApiError::Invalid {
                field: FieldPath::new("value"),
                reason: Reason::new("Zero"),
            }
        );
    }

    #[test]
    fn apply_of_a_changed_spec_updates_the_resource() {
        // ARRANGE
        let service = service();
        service.apply(&[document("a", 1)], now(10)).unwrap();

        // ACT
        let result = service.apply(&[document("a", 2)], now(20)).unwrap();
        let view = service.get(&key("a")).unwrap();

        // ASSERT
        assert_eq!(result.updated, vec![key("a")]);
        assert_eq!(result.created, Vec::new());
        assert_eq!(view.meta().generation.get(), 2);
        assert_eq!(view.spec().downcast_ref::<TestSpec>().unwrap().value, 2);
    }

    #[test]
    fn add_finalizer_to_a_missing_resource_is_not_found() {
        // ARRANGE
        let service = service();

        // ACT
        let result =
            service.add_finalizer(&key("missing"), FINALIZER, Precondition::default(), now(10));

        // ASSERT
        assert_eq!(result.unwrap_err(), ApiError::NotFound);
    }

    #[test]
    fn remove_finalizer_from_a_missing_resource_is_not_found() {
        // ARRANGE
        let service = service();

        // ACT
        let result =
            service.remove_finalizer(&key("missing"), FINALIZER, Precondition::default(), now(10));

        // ASSERT
        assert_eq!(result.unwrap_err(), ApiError::NotFound);
    }

    #[test]
    fn add_finalizer_to_a_terminating_resource_conflicts() {
        // ARRANGE
        let service = service();
        service.apply(&[document("a", 1)], now(10)).unwrap();
        service
            .add_finalizer(&key("a"), FINALIZER, Precondition::default(), now(20))
            .unwrap();
        service
            .delete(&key("a"), Precondition::default(), now(30))
            .unwrap();

        // ACT
        let result =
            service.add_finalizer(&key("a"), "muak.dev/late", Precondition::default(), now(40));

        // ASSERT
        assert_eq!(result.unwrap_err(), ApiError::Conflict);
    }

    #[test]
    fn service_is_send_sync_and_usable_as_a_trait_object() {
        // ARRANGE
        const fn assert_send_sync<T: Send + Sync>() {}
        fn takes(_: &dyn ResourceService) {}
        let service = service();

        // ACT
        assert_send_sync::<StoreService<MemoryStore>>();
        takes(&service);
        let result = service.get(&key("missing"));

        // ASSERT
        assert_eq!(result.unwrap_err(), ApiError::NotFound);
    }

    #[test]
    fn wrong_status_type_is_internal() {
        // ARRANGE
        let service = service();
        service.apply(&[document("a", 1)], now(10)).unwrap();
        let update = StatusUpdate::new(Generation::new(1), TestSpec { value: 1 });

        // ACT
        let result = service.update_status(&key("a"), update, Precondition::default(), now(20));

        // ASSERT
        assert_eq!(result.unwrap_err(), ApiError::Internal);
    }

    #[test]
    fn finalizer_gates_deletion_in_two_phases() {
        // ARRANGE
        let service = service();
        service.apply(&[document("a", 1)], now(10)).unwrap();

        // ACT
        let added = service
            .add_finalizer(&key("a"), FINALIZER, Precondition::default(), now(20))
            .unwrap();
        service
            .delete(&key("a"), Precondition::default(), now(30))
            .unwrap();
        let terminating = service.get(&key("a")).unwrap();
        let removed = service
            .remove_finalizer(&key("a"), FINALIZER, Precondition::default(), now(40))
            .unwrap();
        let gone = service.get(&key("a"));

        // ASSERT
        assert_eq!(added, ResourceVersion::new(2));
        assert_eq!(terminating.meta().deletion_timestamp, Some(now(30)));
        assert!(terminating.meta().finalizers.contains(FINALIZER));
        assert_eq!(removed, ResourceVersion::new(4));
        assert_eq!(gone.unwrap_err(), ApiError::NotFound);
    }

    #[test]
    fn watch_replays_added_then_bookmark() {
        // ARRANGE
        let service = service();
        service.apply(&[document("a", 1)], now(10)).unwrap();

        // ACT
        let stream = service.watch(KIND, ResourceVersion::default());
        let added = stream.recv().unwrap();
        let bookmark = stream.recv().unwrap();

        // ASSERT
        let WatchEvent::Added(view) = added else {
            panic!("expected an added event");
        };
        assert_eq!(view.key(), &key("a"));
        let WatchEvent::Bookmark(version) = bookmark else {
            panic!("expected a bookmark event");
        };
        assert_eq!(version, ResourceVersion::new(1));
    }
}
