//! Controller handler adapter bridging the public callback into the shared engine.

use core::future::Future;
use std::path::Path;

use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::error::ClientError as RuntimeError;
use reconcile_client_unix::transport::ApiClient;

use super::{Context, Handler, Outcome};
use crate::engine::{Step, Worker};
use crate::feed::connected;

pub(super) struct Adapter<H>(pub(super) H);

impl<H: Handler> Worker for Adapter<H> {
    const FETCH_MISSING: bool = true;

    fn process<'a>(
        &'a mut self,
        resource: Resource,
        kind: &'a ResolvedKind,
        client: &'a mut Option<ApiClient>,
        socket: &'a Path,
    ) -> impl Future<Output = Result<Step, RuntimeError>> + Send + 'a {
        reconcile(self, resource, kind, client, socket)
    }
}

async fn reconcile<H: Handler>(
    adapter: &mut Adapter<H>,
    resource: Resource,
    kind: &ResolvedKind,
    client: &mut Option<ApiClient>,
    socket: &Path,
) -> Result<Step, RuntimeError> {
    let api = connected(client, socket).await?;
    let context = Context::new(api, kind.clone());
    let outcome = adapter.0.reconcile(resource, context).await?;

    Ok(match outcome {
        Outcome::Done => Step::Done,
        Outcome::RequeueAfter(duration) => Step::RequeueAfter(duration),
        Outcome::RequeueImmediate => Step::RequeueImmediate,
    })
}
