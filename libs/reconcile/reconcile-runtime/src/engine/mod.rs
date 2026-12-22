//! Shared worker engine backing both controller and executor loops.

mod run;
mod work;
mod worker;

use core::future::Future;
use core::time::Duration;
use std::path::{Path, PathBuf};

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::error::ClientError as RuntimeError;
use reconcile_client_unix::transport::ApiClient;
use tokio::task::JoinHandle;

use crate::Config;
use crate::clock::Timer;

/// Outcome of one shared-engine reconciliation step.
pub(crate) enum Step {
    /// The key is complete and forgotten.
    Done,
    /// The key is rescheduled after the given delay.
    RequeueAfter(Duration),
    /// The key is rescheduled immediately via the ready queue.
    RequeueImmediate,
}

/// Adapter contract connecting controller and executor callbacks to the shared engine.
pub(crate) trait Worker: Send + 'static {
    /// Whether cache misses fetch the latest resource instead of dropping the key.
    const FETCH_MISSING: bool;

    /// Processes one latest resource and returns the queue outcome.
    fn process<'a>(
        &'a mut self,
        resource: Resource,
        kind: &'a ResolvedKind,
        client: &'a mut Option<ApiClient>,
        socket: &'a Path,
    ) -> impl Future<Output = Result<Step, RuntimeError>> + Send + 'a;
}

/// Spawns the shared work loop with watcher, queue, and handler.
pub(crate) fn spawn<H: Worker, T: Timer, P: Into<PathBuf>>(
    socket: P,
    kinds: Vec<ResolvedKind>,
    config: Config,
    timer: T,
    handler: H,
) -> JoinHandle<()> {
    let socket = socket.into();
    let watcher = crate::feed::spawn(&socket, kinds.clone(), &config.watch, &timer);

    tokio::spawn(run::serve(socket, kinds, config, timer, handler, watcher))
}
