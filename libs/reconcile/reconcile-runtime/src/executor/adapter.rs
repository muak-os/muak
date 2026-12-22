//! Executor handler adapter bridging the public callback into the shared engine.

use core::future::Future;
use std::path::Path;

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::error::ClientError as RuntimeError;
use reconcile_client_unix::transport::ApiClient;

use super::Handler;
use crate::Outcome;
use crate::engine::Worker;
use crate::feed::connected;

pub(super) struct Adapter<H>(pub(super) H);

impl<H: Handler> Worker for Adapter<H> {
    const FETCH_MISSING: bool = false;

    fn process<'a>(
        &'a mut self,
        resource: Resource,
        kind: &'a ResolvedKind,
        client: &'a mut Option<ApiClient>,
        socket: &'a Path,
    ) -> impl Future<Output = Result<Outcome, RuntimeError>> + Send + 'a {
        converge(self, resource, kind, client, socket)
    }
}

async fn converge<H: Handler>(
    adapter: &mut Adapter<H>,
    resource: Resource,
    kind: &ResolvedKind,
    client: &mut Option<ApiClient>,
    socket: &Path,
) -> Result<Outcome, RuntimeError> {
    let Some(update) = adapter.0.converge(&resource).await? else {
        return Ok(Outcome::Done);
    };
    let api = connected(client, socket).await?;
    api.update_status(
        kind,
        resource.name(),
        resource.precondition(),
        update.observed_generation,
        update.status,
    )
    .await?;

    Ok(Outcome::Done)
}
