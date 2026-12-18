//! Dynamic resource store state and public operations.

mod apply;
mod commit;
mod finalize;
mod query;
mod restore;
mod status;
mod support;
mod watch;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use std::sync::Mutex;

use reconcile_core::meta::{
    Generation, Resource, ResourceDocument, ResourceKey, ResourceVersion, Timestamp, Uid,
};
use reconcile_core::name::Name;
use reconcile_core::registry::Registry;
use serde_json::Value;

use crate::events::{WatchFeed, WatcherQueue};
use crate::failure::{PersistError, StoreError};
use crate::rings::{KindHistory, KindId};
use crate::types::{
    ApplyError, ApplyInput, ApplyResult, DeleteResult, FinalizerResult, ListResult, Precondition,
    ResourceTarget, ResourceView, ValidatedDocument,
};

/// Dynamic resource store with watch history and transactional persistence hooks.
pub struct Store {
    registry: Arc<Registry>,
    resources: BTreeMap<ResourceKey, Resource>,
    resource_version: ResourceVersion,
    next_uid: Uid,
    history_floor: ResourceVersion,
    history: BTreeMap<KindId, KindHistory>,
    watchers: BTreeMap<KindId, BTreeMap<u64, Arc<Mutex<WatcherQueue>>>>,
    next_watcher_id: u64,
    unregistered: BTreeMap<ResourceKey, Value>,
}

impl Store {
    /// Creates an empty store backed by the given registry.
    #[must_use = "the store must be stored or used"]
    pub fn new(registry: Registry) -> Self {
        Self {
            registry: Arc::new(registry),
            resources: BTreeMap::new(),
            resource_version: ResourceVersion::new(0),
            next_uid: Uid::new(1),
            history_floor: ResourceVersion::new(0),
            history: BTreeMap::new(),
            watchers: BTreeMap::new(),
            next_watcher_id: 1,
            unregistered: BTreeMap::new(),
        }
    }

    /// Returns the registry used to resolve kinds and validate resources.
    #[must_use = "callers need the registry"]
    pub fn registry(&self) -> &Registry {
        self.registry.as_ref()
    }

    /// Returns a shared handle to the store registry.
    #[must_use = "the shared registry must be stored or used"]
    pub fn shared_registry(&self) -> Arc<Registry> {
        Arc::clone(&self.registry)
    }

    /// Returns the current global resource version.
    #[must_use = "callers need the current resource version"]
    pub const fn resource_version(&self) -> ResourceVersion {
        self.resource_version
    }

    /// Returns the current canonical JSON snapshot.
    #[must_use = "the snapshot must be persisted or inspected"]
    pub fn snapshot(&self) -> Value {
        commit::current(self)
    }

    /// Fetches one resource by collection alias.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::UnknownApiVersion`] or [`StoreError::UnknownKind`] for unknown
    /// collections, and [`StoreError::NotFound`] when the resource is absent.
    pub fn get(
        &self,
        api_version: &str,
        collection: &str,
        name: &Name,
    ) -> Result<ResourceView<'_>, StoreError> {
        query::get(self, api_version, collection, name)
    }

    /// Lists resources of one kind sorted by name byte order with paging.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::UnknownApiVersion`] or [`StoreError::UnknownKind`] for unknown
    /// collections, and [`StoreError::InvalidLimit`] when the limit is zero or above
    /// [`crate::types::MAX_LIST_LIMIT`].
    pub fn list<'a>(
        &'a self,
        api_version: &str,
        collection: &str,
        limit: Option<usize>,
        continue_token: Option<&Name>,
    ) -> Result<ListResult<'a>, StoreError> {
        query::list(self, api_version, collection, limit, continue_token)
    }

    /// Opens a watch feed replaying from the requested resource version.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::UnknownApiVersion`], [`StoreError::UnknownKind`], or
    /// [`StoreError::Gone`] when the start version is unavailable.
    pub fn watch(
        &mut self,
        api_version: &str,
        collection: &str,
        from: ResourceVersion,
    ) -> Result<WatchFeed, StoreError> {
        watch::open(self, api_version, collection, from)
    }

    /// Returns the number of live watchers after pruning dropped feeds.
    #[must_use = "callers need the active watcher count"]
    pub fn watcher_count(&mut self) -> usize {
        watch::count(self)
    }

    /// Validates and atomically applies an ordered batch of resource documents.
    ///
    /// # Errors
    ///
    /// Returns duplicate key, unknown kind or API version, validation, terminating spec
    /// conflict, and persistence failures.
    pub fn apply<F>(
        &mut self,
        documents: &[ResourceDocument],
        now: Timestamp,
        persist: &mut F,
    ) -> Result<ApplyResult, StoreError>
    where
        F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
    {
        apply::run(self, documents, now, persist)
    }

    /// Validates raw apply documents in one pass, resolving kinds and defaulting specs.
    ///
    /// # Errors
    ///
    /// Returns [`ApplyError`] with document context for unknown kinds or versions,
    /// duplicate keys, invalid names, and invalid specs.
    pub fn validate_apply(
        &self,
        documents: &[ApplyInput<'_>],
    ) -> Result<Vec<ValidatedDocument>, ApplyError> {
        apply::validate_inputs(self, documents)
    }

    /// Validates resolved resource documents in one pass, defaulting their specs.
    ///
    /// # Errors
    ///
    /// Returns [`ApplyError`] with document context for unknown kinds or versions,
    /// duplicate keys, invalid names, and invalid specs.
    pub fn validate_documents(
        &self,
        documents: &[ResourceDocument],
    ) -> Result<Vec<ValidatedDocument>, ApplyError> {
        apply::validate_documents(self, documents)
    }

    /// Applies documents returned by store validation without revalidating names or specs.
    ///
    /// Documents must come from [`Store::validate_apply`] or [`Store::validate_documents`]
    /// on this same store.
    ///
    /// # Errors
    ///
    /// Returns terminating spec conflict and persistence failures.
    pub fn apply_validated<F>(
        &mut self,
        documents: Vec<ValidatedDocument>,
        now: Timestamp,
        persist: &mut F,
    ) -> Result<ApplyResult, StoreError>
    where
        F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
    {
        apply::validated(self, documents, now, persist)
    }

    /// Replaces a resource status and observed generation after validation.
    ///
    /// # Errors
    ///
    /// Returns no-status, not-found, precondition conflict, validation, observed generation, and
    /// persistence failures.
    pub fn update_status<F>(
        &mut self,
        target: ResourceTarget<'_>,
        precondition: Precondition,
        observed_generation: Generation,
        status: &Value,
        now: Timestamp,
        persist: &mut F,
    ) -> Result<ResourceVersion, StoreError>
    where
        F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
    {
        status::run(
            self,
            target,
            precondition,
            observed_generation,
            status,
            now,
            persist,
        )
    }

    /// Replaces the finalizer list of a resource.
    ///
    /// # Errors
    ///
    /// Returns unknown kind, not-found, precondition conflict, finalizer validation, and
    /// persistence failures.
    pub fn update_finalizers<F>(
        &mut self,
        target: ResourceTarget<'_>,
        precondition: Precondition,
        finalizers: Vec<String>,
        now: Timestamp,
        persist: &mut F,
    ) -> Result<FinalizerResult, StoreError>
    where
        F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
    {
        finalize::update(self, target, precondition, finalizers, now, persist)
    }

    /// Requests deletion of a resource, setting a deletion timestamp when finalizers remain.
    ///
    /// # Errors
    ///
    /// Returns unknown kind, not-found, precondition conflict, and persistence failures.
    pub fn delete<F>(
        &mut self,
        target: ResourceTarget<'_>,
        precondition: Precondition,
        now: Timestamp,
        persist: &mut F,
    ) -> Result<DeleteResult, StoreError>
    where
        F: FnMut(&Value) -> Result<(), PersistError> + ?Sized,
    {
        finalize::delete(self, target, precondition, now, persist)
    }

    /// Restores a store from a canonical JSON snapshot using the given registry.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::InvalidSnapshot`] for invalid snapshot fields, entries,
    /// duplicate keys, or metadata invariants.
    pub fn restore(registry: Registry, snapshot: &Value) -> Result<Self, StoreError> {
        restore::run(registry, snapshot)
    }
}
