//! Type erasure, defaults and thread safety of the store contract types.

pub mod common;

#[cfg(test)]
mod tests {
    use reconcile_core::key::{ApiVersion, Key, Kind, Name};
    use reconcile_core::meta::{Generation, ResourceVersion, Timestamp, Uid};
    use reconcile_store::document::Document;
    use reconcile_store::errors::StoreError;
    use reconcile_store::events::{TryRecvError, WatchEvent, WatchStream};
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{
        ApplyResult, FinalizerOutcome, ListResult, Precondition, Selector, Store,
    };
    use reconcile_store::updates::StatusUpdate;
    use reconcile_store::views::ResourceView;

    use super::common::{KIND, TestSpec, TestStatus, key, now, registry, sample};

    const _: () = assert_send_sync::<ResourceView>();
    const _: () = assert_send_sync::<Document>();
    const _: () = assert_send_sync::<StatusUpdate>();

    struct Stub;

    impl Store for Stub {
        fn add_finalizer(
            &mut self,
            _key: &Key,
            _finalizer: &'static str,
            _precondition: Precondition,
            _now: Timestamp,
        ) -> Result<ResourceVersion, StoreError> {
            Ok(ResourceVersion::new(1))
        }

        fn apply(
            &mut self,
            _documents: &[Document],
            _now: Timestamp,
        ) -> Result<ApplyResult, StoreError> {
            Ok(ApplyResult::default())
        }

        fn delete(
            &mut self,
            _key: &Key,
            _precondition: Precondition,
            _now: Timestamp,
        ) -> Result<(), StoreError> {
            Ok(())
        }

        fn get(&self, _key: &Key) -> Result<Option<ResourceView>, StoreError> {
            Ok(None)
        }

        fn list(&self, _kind: Kind, _selector: &Selector) -> Result<ListResult, StoreError> {
            Ok(ListResult {
                items: Vec::new(),
                resource_version: ResourceVersion::default(),
            })
        }

        fn remove_finalizer(
            &mut self,
            _key: &Key,
            _finalizer: &'static str,
            _precondition: Precondition,
            _now: Timestamp,
        ) -> Result<FinalizerOutcome, StoreError> {
            Ok(FinalizerOutcome::Updated(ResourceVersion::new(1)))
        }

        fn update_status(
            &mut self,
            _key: &Key,
            _status: StatusUpdate,
            _precondition: Precondition,
            _now: Timestamp,
        ) -> Result<ResourceVersion, StoreError> {
            Ok(ResourceVersion::new(1))
        }

        fn watch(&self, kind: Kind, from: ResourceVersion) -> WatchStream {
            MemoryStore::new(registry()).watch(kind, from)
        }

        fn unsubscribe(&self, _id: u64) {}
    }

    const fn assert_send_sync<T: Send + Sync>() {}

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
        assert!(core::ptr::eq(view.meta(), cloned.meta()));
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
        assert_eq!(result.resource_version, ResourceVersion::default());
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
        let added = store.add_finalizer(&key, "finalizer", Precondition::default(), now(0));
        let applied = store.apply(&documents, now(0));
        let deleted = store.delete(&key, Precondition::default(), now(0));
        let fetched = store.get(&key);
        let listed = store.list(KIND, &Selector::all());
        let removed = store.remove_finalizer(&key, "finalizer", Precondition::default(), now(0));
        let update = StatusUpdate::new(Generation::new(1), TestStatus::default());
        let updated = store.update_status(&key, update, Precondition::default(), now(0));
        let stream = store.watch(KIND, ResourceVersion::new(0));

        // ASSERT
        assert_eq!(added, Ok(ResourceVersion::new(1)));
        assert_eq!(
            applied.map(|result| result.resource_version),
            Ok(ResourceVersion::default())
        );
        assert_eq!(deleted, Ok(()));
        assert!(matches!(fetched, Ok(None)));
        assert_eq!(listed.map(|result| result.items.len()), Ok(0));
        assert_eq!(
            removed,
            Ok(FinalizerOutcome::Updated(ResourceVersion::new(1)))
        );
        assert_eq!(updated, Ok(ResourceVersion::new(1)));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::default()
        ));
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Disconnected);
    }

    #[test]
    fn watch_stream_yields_events_and_reports_disconnection() {
        // ARRANGE
        let mut store = MemoryStore::new(registry());
        let documents = [Document::new(
            ApiVersion::new("muak.dev/v1"),
            KIND,
            Name::new("watched").unwrap(),
            TestSpec { value: 1 },
        )];
        store.apply(&documents, now(0)).unwrap();
        let stream = store.watch(KIND, ResourceVersion::default());

        // ACT
        let added = stream.recv();
        let bookmark = stream.recv();
        drop(store);
        let closed = stream.recv();
        let disconnected = stream.try_recv();

        // ASSERT
        assert!(matches!(added, Some(WatchEvent::Added(_))));
        assert!(matches!(
            bookmark,
            Some(WatchEvent::Bookmark(version)) if version == ResourceVersion::new(1)
        ));
        assert!(closed.is_none());
        assert_eq!(disconnected.unwrap_err(), TryRecvError::Disconnected);
    }
}
