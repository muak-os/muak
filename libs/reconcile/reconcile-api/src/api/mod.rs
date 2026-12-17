//! Synchronous resource API service over a static registry and a shared store.

mod feed;
mod read;
mod write;

use alloc::sync::Arc;
use core::time::Duration;
use std::sync::OnceLock;
use std::time::Instant;

use reconcile_core::definition::Definition;
use reconcile_core::key::{Key, Name};
use reconcile_core::meta::{ResourceVersion, Timestamp};
use reconcile_core::registry::Registry;
use reconcile_store::events::{WatchEvent, WatchStream};
use reconcile_store::shared::StoreHandle;
use reconcile_store::store::{Precondition, Store};
use serde_json::Value;

use crate::codec::{self, KindJson};
use crate::errors::ApiError;
use crate::wire;

/// Request and listing limits enforced by the service and the transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Maximum request body size in bytes.
    pub max_body_bytes: usize,
    /// Maximum number of items a list may request through `limit`.
    pub max_list_limit: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body_bytes: 0x0010_0000,
            max_list_limit: 1000,
        }
    }
}

/// Heartbeat and lifetime bounds for watch streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchPolicy {
    /// Interval after which an idle watch emits a bookmark.
    pub heartbeat: Duration,
    /// Maximum duration of one watch stream before it closes.
    pub max_lifetime: Duration,
}

impl Default for WatchPolicy {
    fn default() -> Self {
        Self {
            heartbeat: Duration::from_secs(30),
            max_lifetime: Duration::from_mins(30),
        }
    }
}

/// Query parameters accepted by [`Api::list`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListQuery {
    /// Maximum number of items to return.
    pub limit: Option<usize>,
    /// Name after which to resume paging.
    pub continue_token: Option<String>,
    /// Whether to include computed print columns.
    pub columns: bool,
}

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
pub struct WatchFeed<S: Store> {
    stream: WatchStream,
    definition: &'static Definition,
    codec: &'static dyn KindJson,
    store: Arc<StoreHandle<S>>,
    pending: Option<WatchEvent>,
    last_version: ResourceVersion,
    ended: bool,
}

/// Synchronous resource API service bound to a registry, codec table and shared store.
pub struct Api<S> {
    registry: Registry,
    codecs: &'static [&'static dyn KindJson],
    store: Arc<StoreHandle<S>>,
    clock: fn() -> Timestamp,
    policy: WatchPolicy,
    limits: Limits,
}

impl<S: Store + Send> Api<S> {
    /// Builds a service using the monotonic clock, default watch policy and default limits.
    #[must_use = "the service must be stored or used"]
    pub fn new(
        registry: Registry,
        codecs: &'static [&'static dyn KindJson],
        store: StoreHandle<S>,
    ) -> Self {
        Self {
            registry,
            codecs,
            store: Arc::new(store),
            clock: monotonic_now,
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

    /// Replaces the request and listing limits.
    #[must_use = "the service must be stored or used"]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;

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

    /// Returns the catalog of registered kinds.
    #[must_use = "the catalog must be serialized"]
    pub fn catalog(&self) -> Value {
        wire::catalog(self.registry)
    }

    /// Deletes one resource and returns its identity object.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when the path pair or resource is unknown, [`ApiError::Conflict`] when the precondition is stale, and [`ApiError::Internal`] when the store is poisoned.
    pub fn delete(
        &self,
        api_version: &str,
        plural: &str,
        name: &str,
        precondition: Precondition,
    ) -> Result<Value, ApiError> {
        read::delete(self, api_version, plural, name, precondition)
    }

    /// Returns one resource object, optionally with its print columns.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when the path pair or resource is unknown and [`ApiError::Internal`] when the store is poisoned or the codec does not match the stored type.
    pub fn get(
        &self,
        api_version: &str,
        plural: &str,
        name: &str,
        columns: bool,
    ) -> Result<Value, ApiError> {
        read::get(self, api_version, plural, name, columns)
    }

    /// Lists the resources of one kind in key order with optional limit paging and columns.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::BadRequest`] when `limit` is zero or above the maximum list limit or `continue_token` is not a valid name, [`ApiError::NotFound`] when the path pair is unknown, and [`ApiError::Internal`] when the store is poisoned or the codec does not match the stored type.
    pub fn list(
        &self,
        api_version: &str,
        plural: &str,
        query: ListQuery,
    ) -> Result<Value, ApiError> {
        read::list(self, api_version, plural, query)
    }

    /// Applies a batch of documents atomically across kinds and returns the changed keys.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::RequestTooLarge`] when the body exceeds the body limit, [`ApiError::BadRequest`] when the JSON envelope is malformed, [`ApiError::Invalid`] when a spec fails decoding or validation or a document is unknown or duplicated, and [`ApiError::Internal`] when the store is poisoned or the codec does not match the kind.
    pub fn apply(&self, body: &[u8]) -> Result<Value, ApiError> {
        write::apply(self, body)
    }

    /// Writes the status of one resource for the observed generation.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::RequestTooLarge`] when the body exceeds the body limit, [`ApiError::NotFound`] when the path pair or resource is unknown, [`ApiError::BadRequest`] when the JSON envelope is malformed, [`ApiError::Invalid`] when the status fails decoding, the kind has no status subresource, the observed generation is stale or ahead, or the store rejects the write, [`ApiError::Conflict`] when the precondition is stale, and [`ApiError::Internal`] when the store is poisoned or the codec does not match the stored type.
    pub fn update_status(
        &self,
        api_version: &str,
        plural: &str,
        name: &str,
        precondition: Precondition,
        body: &[u8],
    ) -> Result<Value, ApiError> {
        write::update_status(self, api_version, plural, name, precondition, body)
    }

    /// Opens a watch feed for one kind after `from`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::Gone`] when `from` is older than retained history or ahead of the store, [`ApiError::NotFound`] when the path pair is unknown, and [`ApiError::Internal`] when no codec matches the kind or the store is poisoned.
    pub fn watch(
        &self,
        api_version: &str,
        plural: &str,
        from: ResourceVersion,
    ) -> Result<WatchFeed<S>, ApiError> {
        feed::watch(self, api_version, plural, from)
    }

    /// Resolves a path pair to its definition and codec.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError::NotFound`] when the path pair is unknown and [`ApiError::Internal`] when no codec matches the kind.
    pub(crate) fn resolve(
        &self,
        api_version: &str,
        plural: &str,
    ) -> Result<(&'static Definition, &'static dyn KindJson), ApiError> {
        let definition = self
            .registry
            .by_name(plural)
            .filter(|definition| definition.api_version().as_str() == api_version)
            .ok_or(ApiError::NotFound)?;
        let codec = codec::find(self.codecs, definition.spec_type()).ok_or(ApiError::Internal)?;

        Ok((definition, codec))
    }

    fn now(&self) -> Timestamp {
        (self.clock)()
    }
}

/// Returns process-monotonic milliseconds starting from zero on the first call; tests inject a fixed clock with [`Api::with_clock`].
#[must_use = "the timestamp must be used"]
pub fn monotonic_now() -> Timestamp {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    let elapsed = start.elapsed().as_millis();

    Timestamp::new(u64::try_from(elapsed).unwrap_or(u64::MAX))
}

fn resource_key(definition: &Definition, name: &str) -> Result<Key, ApiError> {
    let name = Name::new(name).map_err(|_error| ApiError::NotFound)?;

    Ok(Key::new(definition.kind(), name))
}
