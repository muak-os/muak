//! Executor handler adapter bridging the public callback into the shared engine.

use core::future::Future;
use std::path::Path;

use super::Handler;
use crate::controller::engine::{Step, Worker};
use crate::discovery::ResolvedKind;
use crate::failure::RuntimeError;
use crate::feed::connected;
use crate::transport::ApiClient;
use crate::wire::object::Resource;

pub(super) struct Adapter<H>(pub(super) H);

impl<H: Handler> Worker for Adapter<H> {
    const FETCH_MISSING: bool = false;

    fn process<'a>(
        &'a mut self,
        resource: Resource,
        kind: &'a ResolvedKind,
        client: &'a mut Option<ApiClient>,
        socket: &'a Path,
    ) -> impl Future<Output = Result<Step, RuntimeError>> + Send + 'a {
        converge(self, resource, kind, client, socket)
    }
}

async fn converge<H: Handler>(
    adapter: &mut Adapter<H>,
    resource: Resource,
    kind: &ResolvedKind,
    client: &mut Option<ApiClient>,
    socket: &Path,
) -> Result<Step, RuntimeError> {
    let Some(update) = adapter.0.converge(&resource).await? else {
        return Ok(Step::Done);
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

    Ok(Step::Done)
}
