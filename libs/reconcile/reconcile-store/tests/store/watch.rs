#[cfg(test)]
mod tests {
    use reconcile_core::meta::{ResourceDocument, ResourceVersion, Timestamp, Uid};
    use reconcile_store::events::WatchEvent;
    use reconcile_store::failure::StoreError;

    use crate::common::{
        LINK_API, PLAIN_API, apply_now, delete_now, drain_feed, finalizers_now, link_doc,
        link_doc_spec, link_spec_up, link_target, name, new_store, plain_doc, precondition,
        status_now, status_ready,
    };

    fn event_type(event: &WatchEvent) -> &'static str {
        match *event {
            WatchEvent::Added(_) => "added",
            WatchEvent::Modified(_) => "modified",
            WatchEvent::Deleted(_) => "deleted",
            WatchEvent::Bookmark(_) => "bookmark",
            WatchEvent::Resync => "resync",
        }
    }

    fn event_version(event: &WatchEvent) -> Option<u64> {
        event.resource_version().map(ResourceVersion::get)
    }

    #[test]
    fn from_zero_replays_snapshot_by_name_then_bookmark_then_live() {
        // ARRANGE
        let mut store = new_store();
        apply_now(
            &mut store,
            &[link_doc("beta"), link_doc("alpha"), plain_doc("p")],
            10,
        )
        .unwrap();

        // ACT
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        let replay = drain_feed(&mut feed);
        let idle = feed.poll_event();
        let live_added = apply_now(&mut store, &[link_doc("gamma")], 20).unwrap();
        let live = drain_feed(&mut feed);

        // ASSERT
        assert_eq!(replay.len(), 3);
        let WatchEvent::Added(ref first) = replay[0] else {
            panic!("expected added event");
        };
        let WatchEvent::Added(ref second) = replay[1] else {
            panic!("expected added event");
        };
        assert_eq!(first.key.name.as_str(), "alpha");
        assert_eq!(first.meta().resource_version, ResourceVersion::new(2));
        assert_eq!(second.key.name.as_str(), "beta");
        assert_eq!(second.meta().resource_version, ResourceVersion::new(1));
        assert_eq!(replay[2], WatchEvent::Bookmark(ResourceVersion::new(3)));
        assert_eq!(idle, None);
        assert!(!feed.is_ended());
        assert_eq!(live_added.resource_version, ResourceVersion::new(4));
        assert_eq!(live.len(), 1);
        let WatchEvent::Added(ref live_event) = live[0] else {
            panic!("expected added event");
        };
        assert_eq!(live_event.key.name.as_str(), "gamma");
        assert_eq!(live_event.meta().resource_version, ResourceVersion::new(4));
    }

    #[test]
    fn from_version_replays_history_then_bookmark_and_live() {
        // ARRANGE
        let mut store = new_store();
        let link_name = name("a");
        apply_now(&mut store, &[link_doc("a")], 10).unwrap();
        apply_now(&mut store, &[link_doc_spec("a", link_spec_up(true))], 11).unwrap();
        apply_now(&mut store, &[plain_doc("p")], 12).unwrap();
        status_now(
            &mut store,
            link_target(&link_name),
            precondition(None, None),
            1,
            &status_ready(true),
            13,
        )
        .unwrap();

        // ACT
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(1))
            .unwrap();
        let replay = drain_feed(&mut feed);
        apply_now(&mut store, &[link_doc_spec("a", link_spec_up(false))], 20).unwrap();
        let live = drain_feed(&mut feed);

        // ASSERT
        let types: Vec<&str> = replay.iter().map(event_type).collect();
        assert_eq!(types, vec!["modified", "modified", "bookmark"]);
        let versions: Vec<Option<u64>> = replay.iter().map(event_version).collect();
        assert_eq!(versions, vec![Some(2), Some(4), Some(4)]);
        let WatchEvent::Modified(ref first) = replay[0] else {
            panic!("expected modified event");
        };
        assert_eq!(first.key.name, link_name);
        assert_eq!(first.meta().generation.get(), 2);
        let WatchEvent::Modified(ref second) = replay[1] else {
            panic!("expected modified event");
        };
        assert_eq!(second.meta().observed_generation.get(), 1);
        assert_eq!(replay[2], WatchEvent::Bookmark(ResourceVersion::new(4)));
        assert_eq!(live.len(), 1);
        assert_eq!(event_type(&live[0]), "modified");
        assert_eq!(event_version(&live[0]), Some(5));
    }

    #[test]
    fn from_current_version_bookmarks_then_delivers_live_events() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("a"), link_doc("b")], 10).unwrap();

        // ACT
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(2))
            .unwrap();
        let replay = drain_feed(&mut feed);
        apply_now(&mut store, &[link_doc("c")], 20).unwrap();
        let live = drain_feed(&mut feed);

        // ASSERT
        assert_eq!(replay, vec![WatchEvent::Bookmark(ResourceVersion::new(2))]);
        assert_eq!(live.len(), 1);
        assert_eq!(event_type(&live[0]), "added");
        assert_eq!(event_version(&live[0]), Some(3));
    }

    #[test]
    fn future_watch_version_returns_gone() {
        // ARRANGE
        let mut store = new_store();

        // ACT
        let empty_future = store
            .watch(LINK_API, "links", ResourceVersion::new(1))
            .err()
            .unwrap();
        apply_now(&mut store, &[link_doc("a")], 10).unwrap();
        let future = store
            .watch(LINK_API, "links", ResourceVersion::new(2))
            .err()
            .unwrap();
        let mut current = store
            .watch(LINK_API, "links", ResourceVersion::new(1))
            .unwrap();

        // ASSERT
        assert_eq!(empty_future, StoreError::Gone);
        assert_eq!(future, StoreError::Gone);
        assert_eq!(
            drain_feed(&mut current),
            vec![WatchEvent::Bookmark(ResourceVersion::new(1))]
        );
    }

    #[test]
    fn history_eviction_returns_gone_only_for_unavailable_versions() {
        // ARRANGE
        let mut store = new_store();
        let documents: Vec<ResourceDocument> = (0_usize..1026_usize)
            .map(|index| plain_doc(&format!("r{index:04}")))
            .collect();
        apply_now(&mut store, &documents, 10).unwrap();

        // ACT
        let missing = store.watch(PLAIN_API, "plains", ResourceVersion::new(1));
        let available = store.watch(PLAIN_API, "plains", ResourceVersion::new(2));

        // ASSERT
        assert_eq!(missing.err(), Some(StoreError::Gone));
        let mut feed = available.unwrap();
        let events = drain_feed(&mut feed);
        assert_eq!(events.len(), 1025);
        assert_eq!(event_version(&events[0]), Some(3));
        assert_eq!(event_version(&events[1023]), Some(1026));
        assert_eq!(
            events[1024],
            WatchEvent::Bookmark(ResourceVersion::new(1026))
        );
    }

    #[test]
    fn watch_queue_holds_capacity_events_without_resync() {
        // ARRANGE
        let mut store = new_store();
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);
        let documents: Vec<ResourceDocument> = (0_usize..64_usize)
            .map(|index| link_doc(&format!("r{index:03}")))
            .collect();

        // ACT
        apply_now(&mut store, &documents, 10).unwrap();
        let delivered = drain_feed(&mut feed);
        let idle = feed.poll_event();
        apply_now(&mut store, &[link_doc("extra")], 20).unwrap();
        let extra = drain_feed(&mut feed);

        // ASSERT
        assert_eq!(delivered.len(), 64);
        assert_eq!(idle, None);
        assert!(!feed.is_ended());
        assert_eq!(extra.len(), 1);
        assert_eq!(event_version(&extra[0]), Some(65));
    }

    #[test]
    fn watch_queue_overflow_collapses_to_terminal_resync_and_ends() {
        // ARRANGE
        let mut store = new_store();
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut feed);
        let documents: Vec<ResourceDocument> = (0_usize..65_usize)
            .map(|index| link_doc(&format!("r{index:03}")))
            .collect();

        // ACT
        apply_now(&mut store, &documents, 10).unwrap();
        let first = feed.poll_event();
        let second = feed.poll_event();
        let ended = feed.is_ended();
        apply_now(&mut store, &[link_doc("after")], 20).unwrap();
        let after = feed.poll_event();

        // ASSERT
        assert_eq!(first, Some(WatchEvent::Resync));
        assert_eq!(second, None);
        assert!(ended);
        assert_eq!(after, None);
        assert!(feed.is_ended());
    }

    #[test]
    fn dropped_feed_unsubscribes_while_other_feeds_continue() {
        // ARRANGE
        let mut store = new_store();
        let mut first = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        let mut second = store
            .watch(LINK_API, "links", ResourceVersion::new(0))
            .unwrap();
        drain_feed(&mut first);
        drain_feed(&mut second);
        let initial_watchers = store.watcher_count();

        // ACT
        drop(first);
        let after_drop = store.watcher_count();
        apply_now(&mut store, &[link_doc("a")], 10).unwrap();
        let received = drain_feed(&mut second);
        let after_event = store.watcher_count();
        drop(second);

        // ASSERT
        assert_eq!(initial_watchers, 2);
        assert_eq!(after_drop, 1);
        assert_eq!(received.len(), 1);
        assert_eq!(event_type(&received[0]), "added");
        assert_eq!(event_version(&received[0]), Some(1));
        assert_eq!(after_event, 1);
        assert_eq!(store.watcher_count(), 0);
    }

    #[test]
    fn replay_includes_terminating_modification_and_deleted_events() {
        // ARRANGE
        let mut store = new_store();
        let link_name = name("a");
        apply_now(&mut store, &[link_doc("a")], 10).unwrap();
        finalizers_now(
            &mut store,
            link_target(&link_name),
            precondition(None, None),
            vec![String::from("reconcile.dev/link")],
            20,
        )
        .unwrap();
        delete_now(
            &mut store,
            link_target(&link_name),
            precondition(None, None),
            30,
        )
        .unwrap();
        finalizers_now(
            &mut store,
            link_target(&link_name),
            precondition(None, None),
            Vec::new(),
            40,
        )
        .unwrap();

        // ACT
        let mut feed = store
            .watch(LINK_API, "links", ResourceVersion::new(1))
            .unwrap();
        let events = drain_feed(&mut feed);

        // ASSERT
        let types: Vec<&str> = events.iter().map(event_type).collect();
        assert_eq!(types, vec!["modified", "modified", "deleted", "bookmark"]);
        let WatchEvent::Modified(ref deleting) = events[1] else {
            panic!("expected modified event");
        };
        assert_eq!(deleting.meta().deletion_timestamp, Some(Timestamp::new(30)));
        let WatchEvent::Deleted(ref deleted) = events[2] else {
            panic!("expected deleted event");
        };
        assert_eq!(deleted.meta().resource_version, ResourceVersion::new(4));
        assert_eq!(deleted.meta().deletion_timestamp, Some(Timestamp::new(30)));
        assert_eq!(deleted.meta().finalizers, Vec::<String>::new());
        assert_eq!(deleted.meta().uid, Uid::new(1));
        assert_eq!(events[3], WatchEvent::Bookmark(ResourceVersion::new(4)));
    }

    #[test]
    fn history_is_isolated_per_kind() {
        // ARRANGE
        let mut store = new_store();
        apply_now(&mut store, &[link_doc("a")], 10).unwrap();
        apply_now(&mut store, &[plain_doc("p")], 11).unwrap();
        apply_now(&mut store, &[link_doc("b")], 12).unwrap();

        // ACT
        let mut plain_feed = store
            .watch(PLAIN_API, "plains", ResourceVersion::new(1))
            .unwrap();
        let mut link_feed = store
            .watch(LINK_API, "links", ResourceVersion::new(1))
            .unwrap();
        let plain_events = drain_feed(&mut plain_feed);
        let link_events = drain_feed(&mut link_feed);

        // ASSERT
        assert_eq!(plain_events.len(), 2);
        let WatchEvent::Added(ref plain_added) = plain_events[0] else {
            panic!("expected added event");
        };
        assert_eq!(plain_added.key.name.as_str(), "p");
        assert_eq!(
            plain_events[1],
            WatchEvent::Bookmark(ResourceVersion::new(3))
        );
        assert_eq!(link_events.len(), 2);
        let WatchEvent::Added(ref link_added) = link_events[0] else {
            panic!("expected added event");
        };
        assert_eq!(link_added.key.name.as_str(), "b");
        assert_eq!(
            link_events[1],
            WatchEvent::Bookmark(ResourceVersion::new(3))
        );
    }

    #[test]
    fn watch_reports_unknown_collection_and_version_errors() {
        // ARRANGE
        let mut store = new_store();

        // ACT
        let unknown_kind = store.watch(LINK_API, "devices", ResourceVersion::new(0));
        let canonical_kind = store
            .watch(LINK_API, "Link", ResourceVersion::new(0))
            .err()
            .unwrap();
        let unknown_version =
            store.watch("missing.reconcile.dev/v1", "links", ResourceVersion::new(0));

        // ASSERT
        assert_eq!(
            unknown_kind.err(),
            Some(StoreError::UnknownKind {
                api_version: String::from(LINK_API),
                kind: String::from("devices"),
            })
        );
        assert_eq!(
            canonical_kind,
            StoreError::UnknownKind {
                api_version: String::from(LINK_API),
                kind: String::from("Link"),
            }
        );
        assert_eq!(
            unknown_version.err(),
            Some(StoreError::UnknownApiVersion {
                api_version: String::from("missing.reconcile.dev/v1"),
            })
        );
    }
}
