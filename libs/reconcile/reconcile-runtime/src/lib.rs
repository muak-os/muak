//! Generic watcher, controller, and executor loops over a shared reconciliation engine.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod clock;
pub mod controller;
pub mod discovery;
mod engine;
pub mod executor;
pub mod failure;
pub mod feed;
mod scheduler;
pub mod transport;
pub mod wire;

use tokio::task::JoinHandle;

use crate::feed::Config as WatchConfig;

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
