//! Behaviour tests for the shared store handle.

pub mod common;

#[cfg(test)]
mod tests {
    use core::any::Any;
    use core::panic::AssertUnwindSafe;
    use std::panic::catch_unwind;
    use std::thread;

    use reconcile_core::definition::{Definition, ValidationContext, ValidationErrors};
    use reconcile_core::meta::{Generation, ResourceVersion};
    use reconcile_core::registry::Registry;
    use reconcile_store::document::Document;
    use reconcile_store::errors::StoreError;
    use reconcile_store::events::{TryRecvError, WatchEvent, WatchStream};
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::shared_store::SharedStore;
    use reconcile_store::store::{FinalizerOutcome, Precondition, Selector};
    use reconcile_store::updates::StatusUpdate;

    use super::common::{
        API_VERSION, KIND, TestResource, TestSpec, TestStatus, key, now, registry,
    };

    const PANIC_DEFINITION: Definition = Definition::for_resource::<TestResource>(
        API_VERSION,
        KIND,
        "tests",
        "test",
        panic_validate,
    )
    .with_status();

    static PANIC_DEFINITIONS: [Definition; 1] = [PANIC_DEFINITION];

    const fn assert_send_sync<T: Send + Sync>() {}

    fn explode() -> ! {
        panic!("validation panic");
    }

    fn panic_validate(
        _spec: &(dyn Any + Send + Sync),
        _context: &ValidationContext,
    ) -> Result<(), ValidationErrors> {
        explode()
    }

    fn test_document(value: u32) -> Document {
        Document::new(API_VERSION, KIND, key("a").name, TestSpec { value })
    }

    fn changed_version(event: WatchEvent) -> Option<ResourceVersion> {
        match event {
            WatchEvent::Added(view) | WatchEvent::Deleted(view) => {
                Some(view.meta().resource_version)
            }
            WatchEvent::Modified { new } => Some(new.meta().resource_version),
            WatchEvent::Bookmark(_) | WatchEvent::Resync => None,
        }
    }

    fn drain_changes(stream: &WatchStream, versions: &mut Vec<ResourceVersion>) {
        while let Ok(event) = stream.try_recv() {
            versions.extend(changed_version(event));
        }
    }

    fn write_series(shared: &SharedStore<MemoryStore>, total: u32) {
        for value in 1..=total {
            shared
                .apply(&[test_document(value)], now(u64::from(value)))
                .unwrap();
        }
    }

    fn read_series(
        shared: &SharedStore<MemoryStore>,
        stream: &WatchStream,
        total: u32,
    ) -> (Vec<ResourceVersion>, ResourceVersion) {
        let mut versions = Vec::new();
        let mut last_version = ResourceVersion::default();
        for _ in 0..total {
            let listed = shared.list(KIND, &Selector::all()).unwrap();
            assert!(listed.resource_version >= last_version);
            assert!(listed.items.len() <= 1);
            last_version = listed.resource_version;
            shared.get(&key("a")).unwrap();
            drain_changes(stream, &mut versions);
        }

        (versions, last_version)
    }

    #[test]
    fn a_shared_reference_delegates_reads_and_writes() {
        // ARRANGE
        let shared = SharedStore::new(MemoryStore::new(registry()));
        let handle: &SharedStore<MemoryStore> = &shared;
        let documents = [test_document(1)];

        // ACT
        let applied = handle.apply(&documents, now(10)).unwrap();
        let view = handle.get(&key("a")).unwrap().unwrap();
        let listed = handle.list(KIND, &Selector::all()).unwrap();

        // ASSERT
        assert_eq!(applied.resource_version, ResourceVersion::new(1));
        assert_eq!(view.spec().downcast_ref::<TestSpec>().unwrap().value, 1);
        assert_eq!(listed.items.len(), 1);
        assert_eq!(listed.resource_version, ResourceVersion::new(1));
    }

    #[test]
    fn a_shared_reference_delegates_status_finalizer_and_delete_flows() {
        // ARRANGE
        let shared = SharedStore::new(MemoryStore::new(registry()));
        shared.apply(&[test_document(1)], now(10)).unwrap();
        let update = StatusUpdate::new(Generation::new(1), TestStatus { ready: true });

        // ACT
        let status = shared
            .update_status(&key("a"), update, Precondition::default(), now(20))
            .unwrap();
        let after_status = shared.get(&key("a")).unwrap().unwrap();
        let added = shared
            .add_finalizer(&key("a"), "muak.dev/hold", Precondition::default(), now(30))
            .unwrap();
        let deleted = shared.delete(&key("a"), Precondition::default(), now(40));
        let terminating = shared.get(&key("a")).unwrap().unwrap();
        let removed = shared
            .remove_finalizer(&key("a"), "muak.dev/hold", Precondition::default(), now(50))
            .unwrap();
        let gone = shared.get(&key("a")).unwrap();

        // ASSERT
        assert_eq!(status, ResourceVersion::new(2));
        assert!(
            after_status
                .status()
                .downcast_ref::<TestStatus>()
                .unwrap()
                .ready
        );
        assert_eq!(added, ResourceVersion::new(3));
        assert_eq!(deleted, Ok(()));
        assert!(terminating.meta().deletion_timestamp.is_some());
        assert_eq!(removed, FinalizerOutcome::Removed(ResourceVersion::new(5)));
        assert!(gone.is_none());
    }

    #[test]
    fn a_shared_reference_streams_and_unsubscribes_watches() {
        // ARRANGE
        let shared = SharedStore::new(MemoryStore::new(registry()));
        shared.apply(&[test_document(1)], now(10)).unwrap();

        // ACT
        let stream = shared.watch(KIND, ResourceVersion::default());
        let replayed = stream.try_recv().unwrap();
        let bookmark = stream.try_recv().unwrap();
        shared.apply(&[test_document(2)], now(20)).unwrap();
        let live = stream.try_recv().unwrap();
        shared.unsubscribe(stream.id());
        shared.apply(&[test_document(3)], now(30)).unwrap();
        let after_unsubscribe = stream.try_recv();

        // ASSERT
        assert!(matches!(replayed, WatchEvent::Added(_)));
        assert!(matches!(
            bookmark,
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));
        assert!(matches!(
            live,
            WatchEvent::Modified { new } if new.meta().resource_version == ResourceVersion::new(2)
        ));
        assert_eq!(after_unsubscribe.unwrap_err(), TryRecvError::Disconnected);
    }

    #[test]
    fn concurrent_writes_and_reads_stay_consistent() {
        // ARRANGE
        let shared = SharedStore::new(MemoryStore::new(registry()));
        let stream = shared.watch(KIND, ResourceVersion::default());
        let total = 64_u32;

        // ACT
        let (mut observed, last_listed) = thread::scope(|scope| {
            let applier = scope.spawn(|| write_series(&shared, total));
            let reader = scope.spawn(|| read_series(&shared, &stream, total));
            applier.join().unwrap();
            reader.join().unwrap()
        });
        drain_changes(&stream, &mut observed);
        let final_view = shared.get(&key("a")).unwrap().unwrap();
        let final_list = shared.list(KIND, &Selector::all()).unwrap();

        // ASSERT
        let expected: Vec<ResourceVersion> = (1..=total)
            .map(|value| ResourceVersion::new(u64::from(value)))
            .collect();
        assert_eq!(observed, expected);
        assert!(last_listed <= ResourceVersion::new(u64::from(total)));
        assert_eq!(final_view.meta().resource_version, ResourceVersion::new(64));
        assert_eq!(
            final_view.spec().downcast_ref::<TestSpec>().unwrap().value,
            total
        );
        assert_eq!(final_list.items.len(), 1);
        assert_eq!(
            final_list.resource_version,
            ResourceVersion::new(u64::from(total))
        );
    }

    #[test]
    fn a_poisoned_store_reports_poisoned_and_closes_its_watches() {
        // ARRANGE
        let shared = SharedStore::new(MemoryStore::new(Registry::new(&PANIC_DEFINITIONS)));
        let documents = [test_document(1)];

        // ACT
        let panicked = catch_unwind(AssertUnwindSafe(|| shared.apply(&documents, now(10))));
        let applied = shared.apply(&documents, now(20));
        let fetched = shared.get(&key("a"));
        let listed = shared.list(KIND, &Selector::all());
        let updated = shared.update_status(
            &key("a"),
            StatusUpdate::new(Generation::new(1), TestStatus { ready: true }),
            Precondition::default(),
            now(30),
        );
        let stream = shared.watch(KIND, ResourceVersion::default());
        shared.unsubscribe(42);

        // ASSERT
        let _panic = panicked.expect_err("apply must panic");
        assert_eq!(applied, Err(StoreError::Poisoned));
        assert!(matches!(fetched, Err(StoreError::Poisoned)));
        assert!(matches!(listed, Err(StoreError::Poisoned)));
        assert_eq!(updated, Err(StoreError::Poisoned));
        assert_eq!(stream.id(), 0);
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Disconnected);
    }

    #[test]
    fn shared_store_is_send_and_sync() {
        // ARRANGE
        let shared = SharedStore::new(MemoryStore::new(registry()));

        // ACT
        let _reference = &shared;

        // ASSERT
        assert_send_sync::<SharedStore<MemoryStore>>();
    }
}
