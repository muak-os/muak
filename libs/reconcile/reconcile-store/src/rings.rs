//! Per-kind watch history rings and replay selection.

use alloc::collections::VecDeque;

use reconcile_core::meta::ResourceVersion;

use crate::events::{HISTORY_CAPACITY, WatchEvent};

/// Identity of a watch history kind as API version plus canonical kind.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct KindId {
    api_version: String,
    kind: String,
}

impl KindId {
    /// Builds a kind identity from its parts.
    pub(crate) fn new(api_version: &str, kind: &str) -> Self {
        Self {
            api_version: api_version.into(),
            kind: kind.into(),
        }
    }

    /// Returns the API version part.
    pub(crate) const fn api_version(&self) -> &str {
        self.api_version.as_str()
    }

    /// Returns the canonical kind part.
    pub(crate) const fn kind(&self) -> &str {
        self.kind.as_str()
    }
}

/// Bounded event ring for one kind with eviction tracking.
pub(crate) struct KindHistory {
    events: VecDeque<WatchEvent>,
    evicted_through: ResourceVersion,
}

impl KindHistory {
    /// Builds an empty ring whose history is known from the given floor onward.
    pub(crate) const fn new(floor: ResourceVersion) -> Self {
        Self {
            events: VecDeque::new(),
            evicted_through: floor,
        }
    }

    /// Returns the highest version for which events might have been evicted.
    pub(crate) const fn evicted_through(&self) -> ResourceVersion {
        self.evicted_through
    }

    /// Appends an event, evicting the oldest event when the ring is full.
    pub(crate) fn push(&mut self, event: WatchEvent) {
        if self.events.len() < HISTORY_CAPACITY {
            self.events.push_back(event);
            return;
        }
        let evicted = self.events.pop_front();
        let version = match evicted {
            Some(previous) => previous.resource_version(),
            None => None,
        };
        if let Some(version) = version {
            self.evicted_through = self.evicted_through.max(version);
        }
        self.events.push_back(event);
    }

    /// Returns retained events strictly newer than the requested version.
    pub(crate) fn replay_after(&self, from: ResourceVersion) -> Vec<WatchEvent> {
        self.events
            .iter()
            .filter(|event| {
                event
                    .resource_version()
                    .is_some_and(|version| version > from)
            })
            .cloned()
            .collect()
    }
}
