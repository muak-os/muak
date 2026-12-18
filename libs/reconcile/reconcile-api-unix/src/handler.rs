//! Request routing, method checks, query dispatch, and API calls.

use alloc::sync::Arc;

use hyper::body::Incoming;
use hyper::http::request::Parts;
use hyper::{Request, Response};
use reconcile_api::api::Api;

use crate::query::ListPlan;
use crate::response::{Body, Rejection};
use crate::route::Action;
use crate::{body, query, response, route, stream};

/// Handles one HTTP/2 request against the API service.
pub(crate) async fn handle(api: Arc<Api>, request: Request<Incoming>) -> Response<Body> {
    let (parts, incoming) = request.into_parts();

    match process(&api, &parts, incoming).await {
        Ok(response) => response,
        Err(rejection) => rejection.response(),
    }
}

async fn process(
    api: &Api,
    parts: &Parts,
    incoming: Incoming,
) -> Result<Response<Body>, Rejection> {
    let target = route::parse(api, parts.uri.path())?;
    let action = route::action(target, &parts.method).ok_or(Rejection::MethodNotAllowed)?;
    let content_type = match action {
        Action::Apply => body::content_type(&parts.headers)?,
        Action::Catalog
        | Action::Collection { .. }
        | Action::Get { .. }
        | Action::Delete { .. }
        | Action::Status { .. }
        | Action::Finalizers { .. } => None,
    };
    let max = api.limits().max_body_bytes;
    body::check_declared_length(&parts.headers, max)?;
    let mut buffer = Vec::new();
    body::collect(incoming, max, &mut buffer).await?;

    dispatch(api, action, parts.uri.query(), content_type, &buffer)
}

fn dispatch(
    api: &Api,
    action: Action<'_>,
    query_text: Option<&str>,
    content_type: Option<&str>,
    body: &[u8],
) -> Result<Response<Body>, Rejection> {
    match action {
        Action::Catalog => {
            query::empty(query_text)?;

            Ok(response::ok(&api.catalog()))
        }
        Action::Apply => {
            query::empty(query_text)?;
            let value = api.apply(content_type, body)?;

            Ok(response::ok(&value))
        }
        Action::Collection {
            api_version,
            collection,
        } => collection_response(api, api_version, collection, query_text),
        Action::Get {
            api_version,
            collection,
            name,
        } => {
            let columns = query::columns(query_text)?;
            let value = api.get(api_version, collection, name, columns)?;

            Ok(response::ok(&value))
        }
        Action::Delete {
            api_version,
            collection,
            name,
        } => {
            let precondition = query::precondition(query_text)?;
            let value = api.delete(api_version, collection, name, precondition)?;

            Ok(response::ok(&value))
        }
        Action::Status {
            api_version,
            collection,
            name,
        } => {
            let precondition = query::precondition(query_text)?;
            let value = api.update_status(api_version, collection, name, precondition, body)?;

            Ok(response::ok(&value))
        }
        Action::Finalizers {
            api_version,
            collection,
            name,
        } => {
            let precondition = query::precondition(query_text)?;
            let value = api.update_finalizers(api_version, collection, name, precondition, body)?;

            Ok(response::ok(&value))
        }
    }
}

fn collection_response(
    api: &Api,
    api_version: &str,
    collection: &str,
    query_text: Option<&str>,
) -> Result<Response<Body>, Rejection> {
    match query::list(query_text)? {
        ListPlan::List(list_query) => {
            let value = api.list(api_version, collection, list_query)?;

            Ok(response::ok(&value))
        }
        ListPlan::Watch(from) => {
            let feed = api.watch(api_version, collection, from.into())?;

            Ok(stream::respond(feed, api.watch_policy()))
        }
    }
}
