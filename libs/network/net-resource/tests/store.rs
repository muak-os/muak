//! Link store round-trip tests.

#[cfg(test)]
mod tests {
    use net_resource::definition::{DEFINITIONS, LINK};
    use net_resource::model::{LinkKind, LinkSpec, LinkStatus};
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::key::{DEFAULT_NAMESPACE, Key, Name};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::registry::Registry;
    use reconcile_core::text::{Message, Reason};
    use reconcile_store::document::Document;
    use reconcile_store::in_memory::MemoryStore;
    use reconcile_store::store::{Precondition, Store as _};
    use reconcile_store::updates::StatusUpdate;

    fn now(milliseconds: u64) -> Timestamp {
        Timestamp::new(milliseconds)
    }

    #[test]
    fn link_round_trips_through_the_store() {
        // ARRANGE
        let mut store = MemoryStore::new(Registry::new(DEFINITIONS));
        let name = Name::new("muak-dummy0").unwrap();
        let key = Key::new(DEFAULT_NAMESPACE, LINK.kind, name);
        let spec = LinkSpec {
            kind: LinkKind::Dummy,
            up: true,
            mtu: Some(1500),
        };
        let documents = [Document::new(
            LINK.api_version,
            LINK.kind,
            name,
            spec.clone(),
        )];

        // ACT
        let applied = store.apply(&documents, now(10)).unwrap();
        let stored = store.get(&key).unwrap().unwrap();

        // ASSERT
        assert_eq!(applied.created, vec![key]);
        assert_eq!(stored.key(), &key);
        assert_eq!(stored.spec().downcast_ref::<LinkSpec>(), Some(&spec));
    }

    #[test]
    fn status_update_replaces_the_link_status() {
        // ARRANGE
        let mut store = MemoryStore::new(Registry::new(DEFINITIONS));
        let name = Name::new("muak-dummy0").unwrap();
        let key = Key::new(DEFAULT_NAMESPACE, LINK.kind, name);
        let spec = LinkSpec {
            kind: LinkKind::Dummy,
            up: true,
            mtu: Some(1500),
        };
        store
            .apply(
                &[Document::new(LINK.api_version, LINK.kind, name, spec)],
                now(10),
            )
            .unwrap();
        let mut conditions = Set::default();
        let condition = Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::new("DummyPresent"),
            message: Message::new("Dummy link present"),
            observed_generation: Generation::new(1),
            last_transition_time: now(10),
        };
        assert!(conditions.set(condition, now(10)));
        let status = LinkStatus {
            ready: true,
            admin: true,
            mtu: Some(1500),
            conditions,
        };

        // ACT
        store
            .update_status(
                &key,
                StatusUpdate::new(Generation::new(1), status.clone()),
                Precondition::default(),
                now(20),
            )
            .unwrap();
        let stored = store.get(&key).unwrap().unwrap();

        // ASSERT
        assert_eq!(stored.status().downcast_ref::<LinkStatus>(), Some(&status));
        assert_eq!(stored.meta().observed_generation, Generation::new(1));
    }

    #[test]
    fn delete_removes_the_link() {
        // ARRANGE
        let mut store = MemoryStore::new(Registry::new(DEFINITIONS));
        let name = Name::new("muak-dummy0").unwrap();
        let key = Key::new(DEFAULT_NAMESPACE, LINK.kind, name);
        let spec = LinkSpec {
            kind: LinkKind::Dummy,
            up: true,
            mtu: None,
        };
        store
            .apply(
                &[Document::new(LINK.api_version, LINK.kind, name, spec)],
                now(10),
            )
            .unwrap();

        // ACT
        store
            .delete(&key, Precondition::default(), now(20))
            .unwrap();

        // ASSERT
        assert!(store.get(&key).unwrap().is_none());
    }
}
