//! Generic watcher, controller, and executor loops over a shared reconciliation engine.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

mod cache;
pub mod clock;
pub mod controller;
mod engine;
pub mod executor;
pub mod feed;
mod scheduler;

use core::time::Duration;

use reconcile_client::wire::{identity, object};
use tokio::task::JoinHandle;

use crate::feed::Config as WatchConfig;

/// Resource cardinality declared by a kind definition.
pub type Cardinality = reconcile_client::catalog::Cardinality;

/// Catalog of kinds returned by the API.
pub type Catalog = reconcile_client::catalog::Catalog;

/// Resolved kind metadata returned by `GET /apis`.
pub type ResolvedKind = reconcile_client::catalog::ResolvedKind;

/// Error resolving a kind from the catalog.
pub type ResolveError = reconcile_client::error::ResolveError;

/// UID and resource version pins sent as query preconditions on writes.
pub type Precondition = identity::Precondition;

/// Fully qualified identity of a wire resource.
pub type ResourceKey = identity::ResourceKey;

/// Parsed wire resource wrapping the raw JSON object.
pub type Resource = object::Resource;

/// Error returned by an API call carrying its HTTP status and error envelope fields.
pub type ApiCallError = reconcile_client_unix::error::ApiCallError;

/// Error returned by runtime watcher, controller, executor, and API helper operations.
pub type RuntimeError = reconcile_client_unix::error::ClientError;

/// Outcome of one reconciliation step returned by a controller callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Reconciliation finished for now and the key is forgotten.
    Done,
    /// Reconcile the key again after the given delay.
    RequeueAfter(Duration),
    /// Reconcile the key again immediately via the ready queue.
    RequeueImmediate,
}

/// Controller loop configuration shared with executor loops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Maximum number of tracked work queue keys.
    pub queue_capacity: usize,
    /// Base backoff delay for callback or write errors in milliseconds.
    pub base_delay_ms: u64,
    /// Maximum backoff delay for callback or write errors in milliseconds.
    pub max_delay_ms: u64,
    /// Optional maximum number of error requeues per key before dropping it.
    pub max_attempts: Option<u32>,
    /// Token-bucket refill rate for immediate conflict requeues per second.
    pub conflict_rate_per_sec: u64,
    /// Token-bucket burst capacity for immediate conflict requeues.
    pub conflict_burst: u64,
    /// Watcher reconnect configuration.
    pub watch: WatchConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            queue_capacity: 1024,
            base_delay_ms: 100,
            max_delay_ms: 5000,
            max_attempts: None,
            conflict_rate_per_sec: 10,
            conflict_burst: 10,
            watch: WatchConfig::default(),
        }
    }
}

/// Running controller or executor loop handle that aborts its task when dropped.
pub struct Handle {
    task: JoinHandle<()>,
}

impl Handle {
    /// Wraps a spawned task handle.
    pub(crate) const fn new(task: JoinHandle<()>) -> Self {
        Self { task }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.task.abort();
    }
}
