//! Generic executor runtime converging watched resources into status observations.

mod adapter;

use core::future::Future;
use std::path::PathBuf;

use adapter::Adapter;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::error::ClientError as RuntimeError;
use serde_json::Value;

use crate::clock::Timer;
use crate::{Config, Handle, engine};

/// Full status update returned by an executor callback.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusUpdate {
    /// Generation described by this status observation.
    pub observed_generation: u64,
    /// Complete desired status object preserving controller-owned fields.
    pub status: Value,
}

/// Executor extension callback implemented by an extension executor.
pub trait Handler: Send + 'static {
    /// Converges one latest resource and returns an optional full status update preserving fields.
    fn converge(
        &mut self,
        resource: &Resource,
    ) -> impl Future<Output = Result<Option<StatusUpdate>, RuntimeError>> + Send;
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
    Handle::new(engine::spawn(
        socket,
        kinds,
        config,
        timer,
        Adapter(handler),
    ))
}
