//! Generic executor runtime converging watched resources into status observations.

mod run;
mod work;
mod worker;

use core::future::Future;
use std::path::PathBuf;

use serde_json::Value;
use tokio::task::JoinHandle;

use crate::clock::Timer;
use crate::discovery::ResolvedKind;
use crate::failure::RuntimeError;
use crate::feed::Config as WatchConfig;
use crate::wire::object::Resource;

/// Full status update returned by an executor callback.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusUpdate {
    /// Generation described by this status observation.
    pub observed_generation: u64,
    /// Complete desired status object preserving controller-owned fields.
    pub status: Value,
}

/// Executor loop configuration.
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

/// Executor extension callback implemented by an extension executor.
pub trait Handler: Send + 'static {
    /// Converges one latest resource and returns an optional full status update preserving fields.
    fn converge(
        &mut self,
        resource: &Resource,
    ) -> impl Future<Output = Result<Option<StatusUpdate>, RuntimeError>> + Send;
}

/// Running executor loop handle that aborts its task when dropped.
pub struct Handle {
    task: JoinHandle<()>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Spawns the executor loop over all watched kinds with injected timer and handler.
#[must_use = "the executor loop stops immediately when the handle is dropped"]
pub fn spawn<H: Handler, T: Timer, P: Into<PathBuf>>(
    socket: P,
    kinds: Vec<ResolvedKind>,
    config: Config,
    timer: T,
    handler: H,
) -> Handle {
    let socket = socket.into();
    let watcher = crate::feed::spawn(&socket, kinds.clone(), &config.watch, &timer);
    let task = tokio::spawn(run::serve(socket, kinds, config, timer, handler, watcher));

    Handle { task }
}
