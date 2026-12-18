//! Watch feed polling, event encoding, and unsubscription on drop.

use reconcile_core::definition::Definition;
use reconcile_core::meta::ResourceVersion;
use reconcile_store::events::{WatchEvent, WatchFeed as StoreFeed};
use serde_json::Value;

use crate::api::Api;
use crate::errors::ApiError;
use crate::wire;

/// One non-blocking poll result from a [`WatchFeed`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchPoll {
    /// Next encoded watch event.
    Event(Value),
    /// No event is ready yet.
    Empty,
    /// The feed ended and must be dropped.
    Ended,
}

/// Open watch feed for one kind that unsubscribes from the store when dropped.
pub struct WatchFeed {
    feed: StoreFeed,
    definition: Definition,
    last_version: ResourceVersion,
    ended: bool,
}

impl WatchFeed {
    /// Returns the resource version of the last encoded event, or `from` before any event.
    #[must_use = "callers need the last sent version"]
    pub const fn last_version(&self) -> ResourceVersion {
        self.last_version
    }

    /// Polls the next encoded event without blocking.
    pub fn poll(&mut self) -> WatchPoll {
        if self.ended {
            return WatchPoll::Ended;
        }

        match self.feed.poll_event() {
            Some(event) => self.encode(&event),
            None if self.feed.is_ended() => {
                self.ended = true;
                WatchPoll::Ended
            }
            None => WatchPoll::Empty,
        }
    }

    fn encode(&mut self, event: &WatchEvent) -> WatchPoll {
        let version = event.resource_version();
        let resync = matches!(*event, WatchEvent::Resync);
        let value = wire::watch_event(&self.definition, event);
        if let Some(version) = version {
            self.last_version = version;
        }
        if resync {
            self.ended = true;
        }

        WatchPoll::Event(value)
    }
}

/// Opens a watch feed for one resolved collection.
pub(crate) fn open(
    api: &Api,
    api_version: &str,
    collection: &str,
    from: ResourceVersion,
) -> Result<WatchFeed, ApiError> {
    let definition = api.resolve(api_version, collection)?.clone();
    let mut store = api.lock()?;
    let feed = store.watch(
        definition.api_version.as_str(),
        definition.plural.as_str(),
        from,
    )?;

    Ok(WatchFeed {
        feed,
        definition,
        last_version: from,
        ended: false,
    })
}

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;

    use reconcile_core::definition::Definition;
    use reconcile_core::meta::{ResourceVersion, Timestamp};
    use reconcile_core::registry::Registry;
    use reconcile_store::store::Store;
    use serde_json::{Value, json};

    use crate::api::Api;
    use crate::types::NoPersistence;

    const fn fixed_clock() -> Timestamp {
        Timestamp::new(5)
    }

    #[test]
    fn dropping_feed_unsubscribes_from_store() {
        // ARRANGE
        let document = json!({
            "api_version": "muak.dev/v1",
            "definition": [{
                "api_version": "example.muak.dev/v1",
                "kind": "Item",
                "plural": "items",
                "singular": "item",
                "spec_schema": {"type": "object"}
            }]
        });
        let definitions = Definition::parse_document(&document).unwrap();
        let registry = Registry::from_definitions(definitions).unwrap();
        let api = Api::new(Store::new(registry), Arc::new(NoPersistence)).with_clock(fixed_clock);
        let body = serde_json::to_vec(&json!([{
            "api_version": "example.muak.dev/v1",
            "kind": "Item",
            "name": "one",
            "spec": {}
        }]))
        .unwrap();
        let applied: Value = api.apply(None, &body).unwrap();
        assert_eq!(applied["resource_version"], json!(1_u64));
        let feed = api
            .watch("example.muak.dev/v1", "items", ResourceVersion::new(1))
            .unwrap();
        assert_eq!(api.live_watchers().unwrap(), 1);

        // ACT
        drop(feed);

        // ASSERT
        assert_eq!(api.live_watchers().unwrap(), 0);
    }
}
