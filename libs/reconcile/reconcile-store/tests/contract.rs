//! Type erasure, defaults and thread safety of the store contract types.

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, TryRecvError};

    use reconcile_core::impl_any_resource;
    use reconcile_core::key::{ApiVersion, DEFAULT_NAMESPACE, Key, Kind, Name};
    use reconcile_core::meta::{Generation, Meta, ResourceVersion, Timestamp, Uid};
    use reconcile_core::resource::Resource;
    use reconcile_store::document::Document;
    use reconcile_store::errors::StoreError;
    use reconcile_store::events::{WatchEvent, WatchStream};
    use reconcile_store::store::{ApplyResult, Precondition, Selector, Store};
    use reconcile_store::updates::StatusUpdate;
    use reconcile_store::views::ResourceView;

    const KIND: Kind = Kind::new("Test");

    const _: () = assert_send_sync::<ResourceView>();

    #[derive(Clone, Default, PartialEq)]
    struct TestSpec {
        value: u32,
    }

    #[derive(Clone, Default)]
    struct TestStatus {
        ready: bool,
    }

    #[derive(Clone)]
    struct TestResource {
        meta: Meta,
        spec: TestSpec,
        status: TestStatus,
    }

    struct Stub;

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

    impl Store for Stub {
        fn apply(&mut self, _documents: &[Document]) -> Result<ApplyResult, StoreError> {
            Ok(ApplyResult::default())
        }

        fn delete(&mut self, _key: &Key, _precondition: Precondition) -> Result<(), StoreError> {
            Ok(())
        }

        fn get(&self, _key: &Key) -> Result<Option<ResourceView>, StoreError> {
            Ok(None)
        }

        fn list(&self, _kind: Kind, _selector: &Selector) -> Result<Vec<ResourceView>, StoreError> {
            Ok(Vec::new())
        }

        fn update_status(
            &mut self,
            _key: &Key,
            _status: StatusUpdate,
            _precondition: Precondition,
        ) -> Result<ResourceVersion, StoreError> {
            Ok(ResourceVersion::new(1))
        }

        fn watch(&self, _kind: Kind, _from: ResourceVersion) -> WatchStream {
            let (_sender, receiver) = mpsc::channel();
            WatchStream::new(receiver)
        }
    }

    const fn assert_send_sync<T: Send + Sync>() {}

    fn key(name: &str) -> Key {
        Key::new(DEFAULT_NAMESPACE, KIND, Name::new(name).unwrap())
    }

    fn sample() -> TestResource {
        let meta = Meta::new(key("sample"), Uid::new(7), Timestamp::new(10));
        let spec = TestSpec { value: 42 };
        let status = TestStatus { ready: true };

        TestResource::new(meta, spec, status)
    }

    #[test]
    fn resource_view_exposes_key_meta_spec_and_status() {
        // ARRANGE
        let resource = sample();
        let expected = resource.meta.key;
        let view = ResourceView::new(Box::new(resource));

        // ACT
        let spec = view.spec().downcast_ref::<TestSpec>().unwrap();
        let status = view.status().downcast_ref::<TestStatus>().unwrap();

        // ASSERT
        assert_eq!(*view.key(), expected);
        assert_eq!(view.meta().uid, Uid::new(7));
        assert_eq!(spec.value, 42);
        assert!(status.ready);
    }

    #[test]
    fn resource_view_clone_reads_the_same_resource() {
        // ARRANGE
        let view = ResourceView::new(Box::new(sample()));

        // ACT
        let cloned = view.clone();
        let spec = cloned.spec().downcast_ref::<TestSpec>().unwrap();

        // ASSERT
        assert_eq!(cloned.key(), view.key());
        assert_eq!(cloned.meta().uid, view.meta().uid);
        assert_eq!(spec.value, 42);
    }

    #[test]
    fn document_spec_downcasts_to_test_spec() {
        // ARRANGE
        let spec = TestSpec { value: 9 };
        let name = Name::new("document").unwrap();
        let document = Document::new(ApiVersion::new("muak.dev/v1"), KIND, name, spec);

        // ACT
        let spec = document.spec.downcast_ref::<TestSpec>().unwrap();

        // ASSERT
        assert_eq!(document.kind, KIND);
        assert_eq!(document.name, name);
        assert_eq!(spec.value, 9);
    }

    #[test]
    fn status_update_keeps_generation_and_status() {
        // ARRANGE
        let status = TestStatus { ready: true };
        let observed_generation = Generation::new(3);

        // ACT
        let update = StatusUpdate::new(observed_generation, status);

        // ASSERT
        assert_eq!(update.observed_generation, observed_generation);
        assert!(update.status.downcast_ref::<TestStatus>().unwrap().ready);
    }

    #[test]
    fn selector_default_matches_all() {
        // ARRANGE
        let selector = <Selector as Default>::default();

        // ACT
        let all = Selector::all();

        // ASSERT
        assert_eq!(selector, all);
    }

    #[test]
    fn defaults_are_empty() {
        // ARRANGE
        let precondition = Precondition::default();
        let result = ApplyResult::default();

        // ACT
        let unpinned = precondition.uid.is_none() && precondition.resource_version.is_none();

        // ASSERT
        assert!(unpinned);
        assert_eq!(result.created, Vec::new());
        assert_eq!(result.updated, Vec::new());
        assert_eq!(result.deleted, Vec::new());
        assert_eq!(result.generation, 0);
    }

    #[test]
    fn store_is_object_safe_and_usable_as_dyn() {
        // ARRANGE
        let mut stub = Stub;
        let store: &mut dyn Store = &mut stub;
        let key = key("dyn");
        let documents = [Document::new(
            ApiVersion::new("muak.dev/v1"),
            KIND,
            Name::new("dyn").unwrap(),
            TestSpec { value: 1 },
        )];

        // ACT
        let applied = store.apply(&documents);
        let deleted = store.delete(&key, Precondition::default());
        let fetched = store.get(&key);
        let listed = store.list(KIND, &Selector::all());
        let update = StatusUpdate::new(Generation::new(1), TestStatus::default());
        let updated = store.update_status(&key, update, Precondition::default());
        let stream = store.watch(KIND, ResourceVersion::new(0));

        // ASSERT
        assert_eq!(applied.map(|result| result.generation), Ok(0));
        assert_eq!(deleted, Ok(()));
        assert!(matches!(fetched, Ok(None)));
        assert_eq!(listed.map(|views| views.len()), Ok(0));
        assert_eq!(updated, Ok(ResourceVersion::new(1)));
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Disconnected);
    }

    #[test]
    fn watch_stream_yields_events_and_reports_disconnection() {
        // ARRANGE
        let (sender, receiver) = mpsc::channel();
        let stream = WatchStream::new(receiver);

        // ACT
        let empty = stream.try_recv();
        sender
            .send(WatchEvent::Bookmark(ResourceVersion::new(1)))
            .unwrap();
        let event = stream.recv();
        drop(sender);
        let closed = stream.recv();
        let disconnected = stream.try_recv();

        // ASSERT
        assert_eq!(empty.unwrap_err(), TryRecvError::Empty);
        match event {
            Some(WatchEvent::Bookmark(version)) => {
                assert_eq!(version, ResourceVersion::new(1));
            }
            _ => panic!("expected a bookmark event"),
        }
        assert!(closed.is_none());
        assert_eq!(disconnected.unwrap_err(), TryRecvError::Disconnected);
    }
}
