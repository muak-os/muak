//! Request dispatch of the HTTP/2 transport.

use alloc::sync::Arc;

use hyper::body::Incoming;
use hyper::{Method, Request, Response};
use reconcile_api::api::Api;
use reconcile_api::errors::ApiError;
use reconcile_store::store::Store;

use super::http::{
    ResponseBody, collect_body, declared_length, error_response, json_response, method_not_allowed,
};
use super::query::{self, Collection};
use super::route::{self, Endpoint};
use super::stream;

pub(crate) async fn handle<S: Store + Send + 'static>(
    api: Arc<Api<S>>,
    request: Request<Incoming>,
) -> Response<ResponseBody> {
    let (parts, body) = request.into_parts();
    let Some(endpoint) = route::parse(&api, parts.uri.path()) else {
        return error_response(&ApiError::NotFound);
    };
    let query = parts.uri.query();
    let method = &parts.method;
    match endpoint {
        Endpoint::Catalog => {
            if method != Method::GET {
                return method_not_allowed();
            }

            json_response(200, &api.catalog())
        }
        Endpoint::Apply => {
            if method != Method::POST {
                return method_not_allowed();
            }
            let max_bytes = api.limits().max_body_bytes;
            let declared = declared_length(&parts.headers);
            match collect_body(body, max_bytes, declared).await {
                Ok(bytes) => respond(&api.apply(&bytes)),
                Err(error) => error_response(&error),
            }
        }
        Endpoint::Collection {
            api_version,
            plural,
        } => collection(&api, method, api_version, plural, query),
        Endpoint::Resource {
            api_version,
            plural,
            name,
        } => resource(&api, method, api_version, plural, name, query),
        Endpoint::Status {
            api_version,
            plural,
            name,
        } => {
            if method != Method::PUT {
                return method_not_allowed();
            }
            status(
                &api,
                api_version,
                plural,
                name,
                query,
                body,
                declared_length(&parts.headers),
            )
            .await
        }
    }
}

fn resource<S: Store + Send>(
    api: &Api<S>,
    method: &Method,
    api_version: &str,
    plural: &str,
    name: &str,
    query_string: Option<&str>,
) -> Response<ResponseBody> {
    if method == Method::GET {
        return match query::columns(query_string) {
            Ok(columns) => respond(&api.get(api_version, plural, name, columns)),
            Err(error) => error_response(&error),
        };
    }
    if method == Method::DELETE {
        return match query::precondition(query_string) {
            Ok(precondition) => respond(&api.delete(api_version, plural, name, precondition)),
            Err(error) => error_response(&error),
        };
    }

    method_not_allowed()
}

fn collection<S: Store + Send + 'static>(
    api: &Api<S>,
    method: &Method,
    api_version: &str,
    plural: &str,
    query_string: Option<&str>,
) -> Response<ResponseBody> {
    if method != Method::GET {
        return method_not_allowed();
    }
    match query::collection(query_string) {
        Ok(Collection::List(list_query)) => respond(&api.list(api_version, plural, list_query)),
        Ok(Collection::Watch(from)) => match api.watch(api_version, plural, from) {
            Ok(feed) => stream::open(feed, api.watch_policy()),
            Err(error) => error_response(&error),
        },
        Err(error) => error_response(&error),
    }
}

async fn status<S: Store + Send + 'static>(
    api: &Api<S>,
    api_version: &str,
    plural: &str,
    name: &str,
    query_string: Option<&str>,
    body: Incoming,
    declared: Option<u64>,
) -> Response<ResponseBody> {
    let precondition = match query::precondition(query_string) {
        Ok(precondition) => precondition,
        Err(error) => return error_response(&error),
    };
    let max_bytes = api.limits().max_body_bytes;
    let bytes = match collect_body(body, max_bytes, declared).await {
        Ok(bytes) => bytes,
        Err(error) => return error_response(&error),
    };

    respond(&api.update_status(api_version, plural, name, precondition, &bytes))
}

fn respond(result: &Result<serde_json::Value, ApiError>) -> Response<ResponseBody> {
    match *result {
        Ok(ref value) => json_response(200, value),
        Err(ref error) => error_response(error),
    }
}
