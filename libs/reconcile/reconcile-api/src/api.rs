//! Synchronous resource API service over a dynamic registry and shared store.

use alloc::sync::Arc;
use std::sync::{Mutex, MutexGuard};

use reconcile_core::definition::Definition;
use reconcile_core::meta::{ResourceVersion, Timestamp};
use reconcile_core::name::Name;
use reconcile_core::registry::Registry;
use reconcile_store::failure::PersistError;
use reconcile_store::store::Store;
use reconcile_store::types::MAX_LIST_LIMIT;
use serde_json::Value;

use crate::errors::ApiError;
use crate::events::{self, WatchFeed};
use crate::types::{Limits, ListQuery, Persistence, Precondition, WatchPolicy};
use crate::{read, wire, write};

/// Synchronous resource API service bound to the registry owned by its shared store.
pub struct Api {
    registry: Arc<Registry>,
    store: Arc<Mutex<Store>>,
    persistence: Arc<dyn Persistence>,
    clock: fn() -> Timestamp,
    policy: WatchPolicy,
    limits: Limits,
}

impl Api {
    /// Builds a service over the store registry using the system clock, default watch policy, and default limits.
    #[must_use = "the service must be stored or used"]
    pub fn new(store: Store, persistence: Arc<dyn Persistence>) -> Self {
        let registry = store.shared_registry();

        Self {
            registry,
            store: Arc::new(Mutex::new(store)),
            persistence,
            clock: unix_now,
            policy: WatchPolicy::default(),
            limits: Limits::default(),
        }
    }

    /// Replaces the clock used to stamp writes.
    #[must_use = "the service must be stored or used"]
    pub const fn with_clock(mut self, clock: fn() -> Timestamp) -> Self {
        self.clock = clock;

        self
    }

    /// Replaces the watch heartbeat and lifetime bounds.
    #[must_use = "the service must be stored or used"]
    pub const fn with_watch_policy(mut self, policy: WatchPolicy) -> Self {
        self.policy = policy;

        self
    }

    /// Replaces the request and listing limits, clamping `max_list_limit` to `1..=1000` to match the store.
    #[must_use = "the service must be stored or used"]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Limits {
            max_body_bytes: limits.max_body_bytes,
            max_list_limit: clamp_list_limit(limits.max_list_limit),
        };

        self
    }

    /// Returns the watch heartbeat and lifetime bounds for the transport.
    #[must_use = "callers need the watch policy"]
    pub const fn watch_policy(&self) -> WatchPolicy {
        self.policy
    }

    /// Returns the request and listing limits for the transport.
    #[must_use = "callers need the limits"]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Returns the registry used by the service.
    #[must_use = "callers need the registry"]
    pub fn registry(&self) -> &Registry {
        self.registry.as_ref()
    }

    /// Returns the catalog of registered kinds in registry order.
    #[must_use = "the catalog must be serialized"]
    pub fn catalog(&self) -> Value {
        wire::catalog(self.registry.as_ref())
    }

    /// Resolves a collection alias to its definition under the exact API version.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when the version and collection pair is unknown.
    pub fn resolve(&self, api_version: &str, collection: &str) -> Result<&Definition, ApiError> {
        self.registry
            .as_ref()
            .by_collection(api_version, collection)
            .ok_or(ApiError::NotFound)
    }

    /// Returns one resource object, optionally with its print columns.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when the path pair or resource is unknown and
    /// [`ApiError::Internal`] when the store lock is poisoned.
    pub fn get(
        &self,
        api_version: &str,
        collection: &str,
        name: &str,
        columns: bool,
    ) -> Result<Value, ApiError> {
        read::get(self, api_version, collection, name, columns)
    }

    /// Lists the resources of one kind in name order with optional paging and columns.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::BadRequest`] when `limit` is zero or above the maximum list limit or
    /// `continue_token` is not a valid name, [`ApiError::NotFound`] when the path pair is unknown,
    /// and [`ApiError::Internal`] when the store lock is poisoned.
    pub fn list(
        &self,
        api_version: &str,
        collection: &str,
        query: ListQuery,
    ) -> Result<Value, ApiError> {
        read::list(self, api_version, collection, query)
    }

    /// Applies JSON or TOML documents atomically across kinds and returns the changed keys.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::RequestTooLarge`] when the body exceeds the body limit,
    /// [`ApiError::BadRequest`] when the content type or document envelope is malformed,
    /// [`ApiError::Invalid`] when a kind, version, name, duplicate, or spec is rejected,
    /// [`ApiError::Conflict`] when a terminating resource changes spec, and
    /// [`ApiError::Internal`] when the lock is poisoned or persistence fails.
    pub fn apply(&self, content_type: Option<&str>, body: &[u8]) -> Result<Value, ApiError> {
        write::apply(self, content_type, body)
    }

    /// Writes the status of one resource for the observed generation.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::RequestTooLarge`] when the body exceeds the body limit,
    /// [`ApiError::NotFound`] when the path pair or resource is unknown,
    /// [`ApiError::BadRequest`] when the body envelope is malformed,
    /// [`ApiError::Invalid`] when the kind has no status subresource, the status fails validation,
    /// or the observed generation is stale or ahead, [`ApiError::Conflict`] when the precondition
    /// is stale, and [`ApiError::Internal`] when the lock is poisoned or persistence fails.
    pub fn update_status(
        &self,
        api_version: &str,
        collection: &str,
        name: &str,
        precondition: Precondition,
        body: &[u8],
    ) -> Result<Value, ApiError> {
        write::update_status(self, api_version, collection, name, precondition, body)
    }

    /// Replaces the finalizer list of one resource.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::RequestTooLarge`] when the body exceeds the body limit,
    /// [`ApiError::NotFound`] when the path pair or resource is unknown,
    /// [`ApiError::BadRequest`] when the body envelope is malformed,
    /// [`ApiError::Invalid`] when finalizer constraints fail, [`ApiError::Conflict`] when the
    /// precondition is stale, and [`ApiError::Internal`] when the lock is poisoned or persistence
    /// fails.
    pub fn update_finalizers(
        &self,
        api_version: &str,
        collection: &str,
        name: &str,
        precondition: Precondition,
        body: &[u8],
    ) -> Result<Value, ApiError> {
        write::update_finalizers(self, api_version, collection, name, precondition, body)
    }

    /// Requests deletion of one resource and returns its identity object.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when the path pair or resource is unknown,
    /// [`ApiError::Conflict`] when the precondition is stale, and [`ApiError::Internal`] when the
    /// lock is poisoned or persistence fails.
    pub fn delete(
        &self,
        api_version: &str,
        collection: &str,
        name: &str,
        precondition: Precondition,
    ) -> Result<Value, ApiError> {
        write::delete(self, api_version, collection, name, precondition)
    }

    /// Opens a watch feed for one kind after `from`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when the path pair is unknown, [`ApiError::Gone`] when
    /// `from` is older than retained history or ahead of the store, and [`ApiError::Internal`]
    /// when the lock is poisoned.
    pub fn watch(
        &self,
        api_version: &str,
        collection: &str,
        from: ResourceVersion,
    ) -> Result<WatchFeed, ApiError> {
        events::open(self, api_version, collection, from)
    }

    /// Locks the shared store for one request.
    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Store>, ApiError> {
        self.store.lock().map_err(|_poison| ApiError::Internal)
    }

    /// Returns the current timestamp from the configured clock.
    pub(crate) fn now(&self) -> Timestamp {
        (self.clock)()
    }

    /// Saves one canonical snapshot through the configured persistence sink.
    pub(crate) fn save(&self, snapshot: &Value) -> Result<(), PersistError> {
        self.persistence.save(snapshot)
    }

    /// Rejects bodies above the configured maximum size.
    pub(crate) const fn check_body_size(&self, body: &[u8]) -> Result<(), ApiError> {
        if body.len() > self.limits.max_body_bytes {
            return Err(ApiError::RequestTooLarge);
        }

        Ok(())
    }

    /// Returns the live watcher count for tests.
    #[cfg(test)]
    pub(crate) fn live_watchers(&self) -> Result<usize, ApiError> {
        Ok(self.lock()?.watcher_count())
    }
}

/// Validates a resource name from a path, mapping invalid names to not found.
pub(crate) fn resource_name(name: &str) -> Result<Name, ApiError> {
    Name::new(name).map_err(|_error| ApiError::NotFound)
}

const fn clamp_list_limit(limit: usize) -> usize {
    if limit == 0 {
        1
    } else if limit > MAX_LIST_LIMIT {
        MAX_LIST_LIMIT
    } else {
        limit
    }
}

fn unix_now() -> Timestamp {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    let clamped = u64::try_from(millis).unwrap_or(u64::MAX);

    Timestamp::new(clamped)
}
