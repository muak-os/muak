//! Behaviour tests for the shared store adapter.

extern crate alloc;

pub mod common;

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use std::sync::Mutex;
    use std::sync::mpsc::TryRecvError;
    use std::thread;

    use reconcile_core::meta::{Generation, ResourceVersion};
    use reconcile_store::document::Document;
    use reconcile_store::errors::StoreError;
    use reconcile_store::events::WatchEvent;
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{FinalizerOutcome, Precondition, Selector, Store as _};
    use reconcile_store::updates::StatusUpdate;

    use super::common::{API_VERSION, KIND, TestSpec, TestStatus, key, now, registry};

    const fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn clones_share_the_same_store() {
        // ARRANGE
        let shared = Arc::new(Mutex::new(MemoryStore::new(registry())));
        let mut writer = Arc::clone(&shared);
        let reader = Arc::clone(&shared);
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];

        // ACT
        let result = writer.apply(&documents, now(10)).unwrap();
        let view = reader.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(result.resource_version, ResourceVersion::new(1));
        assert_eq!(view.spec().downcast_ref::<TestSpec>().unwrap().value, 1);
    }

    #[test]
    fn another_clone_lists_and_watches_the_applied_document() {
        // ARRANGE
        let shared = Arc::new(Mutex::new(MemoryStore::new(registry())));
        let mut writer = Arc::clone(&shared);
        let reader = Arc::clone(&shared);
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        writer.apply(&documents, now(10)).unwrap();
        let stream = reader.watch(KIND, ResourceVersion::default());

        // ACT
        let listed = reader.list(KIND, &Selector::all()).unwrap();

        // ASSERT
        assert_eq!(listed.len(), 1);
        let WatchEvent::Added(view) = stream.try_recv().unwrap() else {
            panic!("expected an added event");
        };
        assert_eq!(*view.key(), key("a"));
        assert!(matches!(
            stream.try_recv().unwrap(),
            WatchEvent::Bookmark(version) if version == ResourceVersion::new(1)
        ));
    }

    #[test]
    fn another_clone_reads_a_status_written_through_one() {
        // ARRANGE
        let shared = Arc::new(Mutex::new(MemoryStore::new(registry())));
        let mut writer = Arc::clone(&shared);
        let reader = Arc::clone(&shared);
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        writer.apply(&documents, now(10)).unwrap();
        let update = StatusUpdate::new(Generation::new(1), TestStatus { ready: true });

        // ACT
        let version = writer
            .update_status(&key("a"), update, Precondition::default(), now(20))
            .unwrap();
        let view = reader.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(version, ResourceVersion::new(2));
        assert!(view.status().downcast_ref::<TestStatus>().unwrap().ready);
    }

    #[test]
    fn another_clone_reads_a_finalizer_round_trip() {
        // ARRANGE
        let shared = Arc::new(Mutex::new(MemoryStore::new(registry())));
        let mut writer = Arc::clone(&shared);
        let reader = Arc::clone(&shared);
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        writer.apply(&documents, now(10)).unwrap();

        // ACT
        let added = writer
            .add_finalizer(&key("a"), "muak.dev/hold", Precondition::default(), now(20))
            .unwrap();
        let with_finalizer = reader.get(&key("a")).unwrap().unwrap();
        let removed = writer
            .remove_finalizer(&key("a"), "muak.dev/hold", Precondition::default(), now(30))
            .unwrap();
        let without_finalizer = reader.get(&key("a")).unwrap().unwrap();

        // ASSERT
        assert_eq!(added, ResourceVersion::new(2));
        assert_eq!(with_finalizer.meta().finalizers.len(), 1);
        assert_eq!(removed, FinalizerOutcome::Updated(ResourceVersion::new(3)));
        assert!(without_finalizer.meta().finalizers.is_empty());
    }

    #[test]
    fn a_poisoned_store_reports_poisoned_and_closes_its_watches() {
        // ARRANGE
        let shared = Arc::new(Mutex::new(MemoryStore::new(registry())));
        let mut writer = Arc::clone(&shared);
        let reader = Arc::clone(&shared);
        let poisoner = Arc::clone(&shared);
        let documents = [Document::new(
            API_VERSION,
            KIND,
            key("a").name,
            TestSpec { value: 1 },
        )];
        let panicked = thread::spawn(move || {
            let _guard = poisoner.lock().unwrap();
            panic!("poison the store");
        })
        .join()
        .is_err();

        // ACT
        let applied = writer.apply(&documents, now(10));
        let fetched = writer.get(&key("a"));
        let stream = reader.watch(KIND, ResourceVersion::default());

        // ASSERT
        assert!(panicked);
        assert_eq!(applied, Err(StoreError::Poisoned));
        assert!(matches!(fetched, Err(StoreError::Poisoned)));
        assert_eq!(stream.id(), 0);
        assert_eq!(stream.try_recv().unwrap_err(), TryRecvError::Disconnected);
    }

    #[test]
    fn shared_store_is_send_and_sync() {
        // ARRANGE
        let shared = Arc::new(Mutex::new(MemoryStore::new(registry())));

        // ACT
        let _clone = Arc::clone(&shared);

        // ASSERT
        assert_send_sync::<Arc<Mutex<MemoryStore>>>();
    }
}
