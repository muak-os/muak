//! Watch feed replay, live events, overflow, and lifecycle tests.

pub mod common;

#[cfg(test)]
mod tests {
    use reconcile_api::errors::ApiError;
    use reconcile_api::events::WatchPoll;
    use reconcile_core::meta::ResourceVersion;
    use serde_json::{Value, json};

    use crate::common::{
        LINK_API, LINK_KIND, PLAIN_API, PLAIN_KIND, api, apply_toml_body, document, link_document,
        precondition, status_body,
    };

    fn event(poll: WatchPoll) -> Value {
        let WatchPoll::Event(value) = poll else {
            panic!("expected an event, got {poll:?}");
        };

        value
    }

    fn watch_error<T>(result: Result<T, ApiError>) -> ApiError {
        match result {
            Ok(_feed) => panic!("expected a watch error"),
            Err(error) => error,
        }
    }

    fn plain_batch(prefix: &str, count: usize) -> Vec<u8> {
        let documents = (0..count)
            .map(|index| {
                document(
                    PLAIN_API,
                    PLAIN_KIND,
                    &format!("{prefix}{index:04}"),
                    json!({}),
                )
            })
            .collect::<Vec<_>>();

        apply_toml_body(&documents)
    }

    #[test]
    fn watch_replays_snapshot_then_bookmark_and_live_events() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document("a", json!({})), link_document("b", json!({}))]),
        )
        .unwrap();

        // ACT
        let mut feed = api
            .watch(LINK_API, "links", ResourceVersion::default())
            .unwrap();
        let first = event(feed.poll());
        let second = event(feed.poll());
        let bookmark = event(feed.poll());
        let idle = feed.poll();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document("c", json!({}))]),
        )
        .unwrap();
        let added = event(feed.poll());
        api.update_status(
            LINK_API,
            "links",
            "a",
            precondition(None, None),
            &status_body(1, json!({"ready": true})),
        )
        .unwrap();
        let modified = event(feed.poll());
        api.delete(LINK_API, "links", "c", precondition(None, None))
            .unwrap();
        let deleted = event(feed.poll());
        let after_deleted = feed.poll();

        // ASSERT
        assert_eq!(first["type"], json!("added"));
        assert_eq!(first["resource"]["name"], json!("a"));
        assert_eq!(first["resource"]["kind"], json!(LINK_KIND));
        assert_eq!(first["resource"]["resource_version"], json!(1_u64));
        assert_eq!(first["resource"]["status"], json!({}));
        assert!(first["resource"].get("columns").is_none());
        assert_eq!(second["type"], json!("added"));
        assert_eq!(second["resource"]["name"], json!("b"));
        assert_eq!(second["resource"]["resource_version"], json!(2_u64));
        assert_eq!(
            bookmark,
            json!({"type": "bookmark", "resource_version": 2_u64})
        );
        assert_eq!(idle, WatchPoll::Empty);
        assert_eq!(added["type"], json!("added"));
        assert_eq!(added["resource"]["name"], json!("c"));
        assert_eq!(added["resource"]["resource_version"], json!(3_u64));
        assert_eq!(modified["type"], json!("modified"));
        assert_eq!(modified["resource"]["name"], json!("a"));
        assert_eq!(modified["resource"]["status"], json!({"ready": true}));
        assert_eq!(modified["resource"]["resource_version"], json!(4_u64));
        assert_eq!(deleted["type"], json!("deleted"));
        assert_eq!(deleted["resource"]["name"], json!("c"));
        assert_eq!(deleted["resource"]["resource_version"], json!(5_u64));
        assert_eq!(after_deleted, WatchPoll::Empty);
        assert_eq!(feed.last_version(), ResourceVersion::new(5));
    }

    #[test]
    fn watch_from_version_replays_history_and_bookmark() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[
                link_document("a", json!({})),
                link_document("b", json!({})),
                link_document("c", json!({})),
            ]),
        )
        .unwrap();

        // ACT
        let mut feed = api.watch(LINK_API, "ln", ResourceVersion::new(1)).unwrap();
        let initial_version = feed.last_version();
        let first = event(feed.poll());
        let second = event(feed.poll());
        let bookmark = event(feed.poll());
        let idle = feed.poll();
        let mut current = api
            .watch(LINK_API, "links", ResourceVersion::new(3))
            .unwrap();
        let current_bookmark = event(current.poll());

        // ASSERT
        assert_eq!(initial_version, ResourceVersion::new(1));
        assert_eq!(first["type"], json!("added"));
        assert_eq!(first["resource"]["name"], json!("b"));
        assert_eq!(first["resource"]["resource_version"], json!(2_u64));
        assert_eq!(second["type"], json!("added"));
        assert_eq!(second["resource"]["name"], json!("c"));
        assert_eq!(second["resource"]["resource_version"], json!(3_u64));
        assert_eq!(
            bookmark,
            json!({"type": "bookmark", "resource_version": 3_u64})
        );
        assert_eq!(idle, WatchPoll::Empty);
        assert_eq!(feed.last_version(), ResourceVersion::new(3));
        assert_eq!(
            current_bookmark,
            json!({"type": "bookmark", "resource_version": 3_u64})
        );
    }

    #[test]
    fn watch_rejects_unknown_paths_and_unavailable_versions() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document("a", json!({}))]),
        )
        .unwrap();

        // ACT
        let future = watch_error(api.watch(LINK_API, "links", ResourceVersion::new(5)));
        let unknown = watch_error(api.watch(LINK_API, "ghosts", ResourceVersion::default()));
        let wrong_version = watch_error(api.watch(
            "network.reconcile.dev/v2",
            "links",
            ResourceVersion::default(),
        ));

        // ASSERT
        assert_eq!(future, ApiError::Gone);
        assert_eq!(unknown, ApiError::NotFound);
        assert_eq!(wrong_version, ApiError::NotFound);
    }

    #[test]
    fn watch_from_evicted_history_is_gone() {
        // ARRANGE
        let api = api();
        api.apply(Some("application/toml"), &plain_batch("p", 1030))
            .unwrap();

        // ACT
        let evicted = watch_error(api.watch(PLAIN_API, "plains", ResourceVersion::new(1)));
        let current = api.watch(PLAIN_API, "plains", ResourceVersion::new(1030));
        let mut feed = current.unwrap();
        let bookmark = event(feed.poll());

        // ASSERT
        assert_eq!(evicted, ApiError::Gone);
        assert_eq!(
            bookmark,
            json!({"type": "bookmark", "resource_version": 1030_u64})
        );
    }

    #[test]
    fn watch_overflow_emits_terminal_resync_and_ends() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[document(PLAIN_API, PLAIN_KIND, "seed", json!({}))]),
        )
        .unwrap();
        let mut feed = api
            .watch(PLAIN_API, "plains", ResourceVersion::new(1))
            .unwrap();
        let bookmark = event(feed.poll());

        // ACT
        api.apply(Some("application/toml"), &plain_batch("q", 70))
            .unwrap();
        let resync = event(feed.poll());
        let first_end = feed.poll();
        let second_end = feed.poll();

        // ASSERT
        assert_eq!(
            bookmark,
            json!({"type": "bookmark", "resource_version": 1_u64})
        );
        assert_eq!(resync, json!({"type": "resync"}));
        assert_eq!(first_end, WatchPoll::Ended);
        assert_eq!(second_end, WatchPoll::Ended);
        assert_eq!(feed.last_version(), ResourceVersion::new(1));
    }

    #[test]
    fn dropped_feed_does_not_block_later_writes_or_reopen() {
        // ARRANGE
        let api = api();
        api.apply(
            Some("application/toml"),
            &apply_toml_body(&[link_document("seed", json!({}))]),
        )
        .unwrap();
        let mut feed = api
            .watch(LINK_API, "links", ResourceVersion::new(1))
            .unwrap();
        let _bookmark = event(feed.poll());

        // ACT
        drop(feed);
        let applied = api
            .apply(
                Some("application/toml"),
                &apply_toml_body(&[link_document("next", json!({}))]),
            )
            .unwrap();
        let mut reopened = api
            .watch(LINK_API, "links", ResourceVersion::default())
            .unwrap();
        let first = event(reopened.poll());
        let second = event(reopened.poll());

        // ASSERT
        assert_eq!(applied["resource_version"], json!(2_u64));
        assert_eq!(first["type"], json!("added"));
        assert_eq!(first["resource"]["name"], json!("next"));
        assert_eq!(second["type"], json!("added"));
        assert_eq!(second["resource"]["name"], json!("seed"));
    }
}
