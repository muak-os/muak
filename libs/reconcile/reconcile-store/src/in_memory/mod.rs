//! In-memory [`Store`] backed by ordered maps.

mod apply;
mod delete;
mod finalizer;
mod status;
mod watch;

use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use core::cell::{Cell, RefCell};

use reconcile_core::any::ErasedResource;
use reconcile_core::definition::Definition;
use reconcile_core::key::{Key, Kind};
use reconcile_core::meta::{ResourceVersion, Timestamp};
use reconcile_core::registry::Registry;

use crate::document::Document;
use crate::errors::{StoreError, invalid};
use crate::events::{Publisher, WatchEvent, WatchStream};
use crate::store::{ApplyResult, FinalizerOutcome, ListResult, Precondition, Selector, Store};
use crate::updates::StatusUpdate;
use crate::views::ResourceView;

pub(crate) const MAX_HISTORY: usize = 1024;

/// Single-writer, in-memory resource store with definitions keyed by [`Kind`] and resources by [`Key`].
pub struct MemoryStore {
    definitions: BTreeMap<Kind, &'static Definition>,
    resources: BTreeMap<Key, Arc<dyn ErasedResource>>,
    watchers: RefCell<Vec<Watcher>>,
    next_watcher: Cell<u64>,
    history: BTreeMap<Kind, VecDeque<HistoryEntry>>,
    next_uid: u64,
    resource_version: ResourceVersion,
}

impl MemoryStore {
    /// Builds an empty store backed by the given registry.
    #[must_use = "the store must be used"]
    pub fn new(registry: Registry) -> Self {
        let definitions = registry
            .definitions()
            .iter()
            .map(|definition| (definition.kind(), definition))
            .collect();

        Self {
            definitions,
            resources: BTreeMap::new(),
            watchers: RefCell::new(Vec::new()),
            next_watcher: Cell::new(1),
            history: BTreeMap::new(),
            next_uid: 1,
            resource_version: ResourceVersion::default(),
        }
    }

    fn definition(&self, kind: Kind) -> Result<&'static Definition, StoreError> {
        self.definitions
            .get(&kind)
            .copied()
            .ok_or_else(|| invalid("kind", "UnknownKind"))
    }

    fn check(resource: &dyn ErasedResource, precondition: Precondition) -> Result<(), StoreError> {
        let meta = resource.meta();
        if precondition.uid.is_some_and(|uid| uid != meta.uid) {
            return Err(StoreError::Conflict {
                uid: meta.uid,
                resource_version: meta.resource_version,
            });
        }
        if precondition
            .resource_version
            .is_some_and(|version| version != meta.resource_version)
        {
            return Err(StoreError::Conflict {
                uid: meta.uid,
                resource_version: meta.resource_version,
            });
        }

        Ok(())
    }

    const fn next_version(&mut self) -> ResourceVersion {
        self.resource_version = self.resource_version.next();

        self.resource_version
    }

    fn record(&mut self, kind: Kind, version: ResourceVersion, event: &WatchEvent) {
        let ring = self.history.entry(kind).or_default();
        ring.push_back(HistoryEntry {
            version,
            event: event.clone(),
        });
        if ring.len() > MAX_HISTORY {
            ring.pop_front();
        }

        self.watchers
            .get_mut()
            .retain(|watcher| watcher.kind != kind || watcher.publisher.send(event.clone()));
    }
}

impl Store for MemoryStore {
    fn add_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        finalizer::add(self, key, finalizer, precondition, now)
    }

    fn apply(&mut self, documents: &[Document], now: Timestamp) -> Result<ApplyResult, StoreError> {
        apply::run(self, documents, now)
    }

    fn delete(
        &mut self,
        key: &Key,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        delete::run(self, key, precondition, now)
    }

    fn get(&self, key: &Key) -> Result<Option<ResourceView>, StoreError> {
        Ok(self
            .resources
            .get(key)
            .map(|resource| ResourceView::shared(Arc::clone(resource))))
    }

    fn list(&self, kind: Kind, _selector: &Selector) -> Result<ListResult, StoreError> {
        let items = self
            .resources
            .iter()
            .filter(|entry| entry.0.kind == kind)
            .map(|entry| ResourceView::shared(Arc::clone(entry.1)))
            .collect();

        Ok(ListResult {
            items,
            resource_version: self.resource_version,
        })
    }

    fn remove_finalizer(
        &mut self,
        key: &Key,
        finalizer: &'static str,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<FinalizerOutcome, StoreError> {
        finalizer::remove(self, key, finalizer, precondition, now)
    }

    fn update_status(
        &mut self,
        key: &Key,
        status: StatusUpdate,
        precondition: Precondition,
        now: Timestamp,
    ) -> Result<ResourceVersion, StoreError> {
        status::update(self, key, &status, precondition, now)
    }

    fn watch(&self, kind: Kind, from: ResourceVersion) -> WatchStream {
        watch::open(self, kind, from)
    }

    fn unsubscribe(&self, id: u64) {
        self.watchers
            .borrow_mut()
            .retain(|watcher| watcher.id != id);
    }
}

struct Watcher {
    id: u64,
    kind: Kind,
    publisher: Publisher,
}

struct HistoryEntry {
    version: ResourceVersion,
    event: WatchEvent,
}
