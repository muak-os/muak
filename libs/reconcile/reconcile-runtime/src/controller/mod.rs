//! Generic controller runtime coordinating watched resources and work-queue reconciliation.

mod adapter;

use core::future::Future;
use core::time::Duration;
use std::path::PathBuf;

use adapter::Adapter;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::error::ClientError as RuntimeError;
use reconcile_client_unix::transport::ApiClient;
use serde_json::Value;

use crate::clock::Timer;
use crate::{Config, Handle, engine};

/// Outcome returned by a controller reconcile callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Reconciliation finished for now and the key is forgotten.
    Done,
    /// Reconcile the key again after the given delay.
    RequeueAfter(Duration),
    /// Reconcile the key again immediately via the ready queue.
    RequeueImmediate,
}

/// Borrowed client context passed to controller callbacks for latest-resource writes.
pub struct Context<'a> {
    client: &'a mut ApiClient,
    kind: &'a ResolvedKind,
}

impl<'a> Context<'a> {
    /// Returns the resolved kind whose resource is being reconciled.
    #[must_use = "returns the resolved kind"]
    pub const fn kind(&self) -> &ResolvedKind {
        self.kind
    }

    /// Fetches the newest resource object by name.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the GET request fails or returns an error envelope.
    pub async fn get(&mut self, name: &str) -> Result<Resource, RuntimeError> {
        self.client.get_resource(self.kind, name).await
    }

    /// Replaces full status preserving caller-built fields, pinned to the resource version.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the write fails, including conflict envelopes.
    pub async fn update_status(
        &mut self,
        resource: &Resource,
        observed_generation: u64,
        status: Value,
    ) -> Result<u64, RuntimeError> {
        self.client
            .update_status(
                self.kind,
                resource.name(),
                resource.precondition(),
                observed_generation,
                status,
            )
            .await
    }

    /// Replaces finalizers pinned to the resource UID and resource version.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the write fails, including conflict envelopes.
    pub async fn update_finalizers(
        &mut self,
        resource: &Resource,
        finalizers: &[String],
    ) -> Result<u64, RuntimeError> {
        self.client
            .update_finalizers(
                self.kind,
                resource.name(),
                resource.precondition(),
                finalizers,
            )
            .await
    }

    /// Deletes the resource pinned to its UID and resource version.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError`] when the delete fails, including conflict envelopes.
    pub async fn delete(&mut self, resource: &Resource) -> Result<(), RuntimeError> {
        self.client
            .delete_resource(self.kind, resource.name(), resource.precondition())
            .await
    }

    /// Creates a callback context borrowing a client and resolved kind.
    pub(crate) const fn new(client: &'a mut ApiClient, kind: &'a ResolvedKind) -> Self {
        Self { client, kind }
    }
}

/// Controller extension callback implemented by an extension controller.
pub trait Handler: Send + 'static {
    /// Reconciles one latest resource using helper writes through `context`.
    fn reconcile<'a>(
        &'a mut self,
        resource: Resource,
        context: Context<'a>,
    ) -> impl Future<Output = Result<Outcome, RuntimeError>> + Send + 'a;
}

/// Spawns the controller loop over all watched kinds with injected timer and handler.
#[must_use = "the controller loop stops immediately when the handle is dropped"]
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
