//! HTTP/2 JSON handlers for workloadd.

mod upload;
mod vm;

use api::error::ApiError;
use api::route::{Lookup, Method, Params, Route, Service};
use api_http::MAX_UPLOAD_BODY;
use api_http::body::Body;
use api_http::query::Query;
use hyper::body::Incoming;
use hyper::{Request, Response};

use crate::actor::{Error as ActorError, VmHandle};

/// Handles an incoming VM API request with the production upload limit.
pub(crate) async fn handle_request(
    handle: &VmHandle,
    req: Request<Incoming>,
) -> Result<Response<Body>, ApiError> {
    handle_with_limit(handle, req, MAX_UPLOAD_BODY).await
}

pub(crate) async fn handle_with_limit(
    handle: &VmHandle,
    req: Request<Incoming>,
    upload_limit: u64,
) -> Result<Response<Body>, ApiError> {
    let path = req.uri().path().to_owned();
    let (route, params) = lookup(req.method().as_str(), &path)?;
    let query = Query::parse(req.uri().query(), allowed_query(route.pattern))?;
    let vm_id = params
        .get("vm_id")
        .map(api_http::query::parse_path_param)
        .transpose()?;
    if vm_id.as_deref().is_some_and(is_invalid_vm_id) {
        return Err(ApiError::invalid_request("invalid vm_id"));
    }

    match (route.method, route.pattern) {
        (Method::Post, "/v1/vms") => vm::create(handle, req).await,
        (Method::Post, "/v1/vms/{vm_id}/start") => vm::start(handle, required(vm_id)?).await,
        (Method::Post, "/v1/vms/{vm_id}/stop") => vm::stop(handle, required(vm_id)?, req).await,
        (Method::Delete, "/v1/vms/{vm_id}") => vm::delete(handle, required(vm_id)?).await,
        (Method::Get, "/v1/vms/{vm_id}") => vm::get(handle, required(vm_id)?).await,
        (Method::Get, "/v1/vms") => vm::list(handle).await,
        (Method::Put, "/v1/vms/{vm_id}/files") => {
            upload::upload_with_limit(handle, required(vm_id)?, &query, req, upload_limit).await
        }
        (Method::Get, "/v1/vms/{vm_id}/serial-log") => {
            vm::serial_log(handle, required(vm_id)?, &query).await
        }
        _ => Err(ApiError::not_found("route not found")),
    }
}

pub(super) fn map_actor_error(error: ActorError) -> ApiError {
    match error {
        ActorError::NotFound(message) => ApiError::not_found(message),
        ActorError::Conflict(message) => ApiError::conflict(message),
        ActorError::Precondition(message) => ApiError::failed_precondition(message),
        ActorError::Internal(error) => ApiError::internal(format!("{error:#}")),
    }
}

fn lookup<'a>(method_text: &str, path: &'a str) -> Result<(&'static Route, Params<'a>), ApiError> {
    let Some(method) = Method::parse(method_text) else {
        return Err(method_error(path));
    };

    match api::route::resolve(method, path) {
        Lookup::Found { route, params } if route.service == Service::Vm => Ok((route, params)),
        Lookup::Found { .. } | Lookup::NotFound => Err(ApiError::not_found("route not found")),
        Lookup::MethodNotAllowed => Err(ApiError::method_not_allowed("method not allowed")),
    }
}

fn method_error(path: &str) -> ApiError {
    let known = [Method::Get, Method::Post, Method::Put, Method::Delete]
        .into_iter()
        .any(|candidate| matches!(api::route::resolve(candidate, path), Lookup::Found { .. }));

    if known {
        ApiError::method_not_allowed("method not allowed")
    } else {
        ApiError::not_found("route not found")
    }
}

fn allowed_query(pattern: &str) -> &'static [&'static str] {
    match pattern {
        "/v1/vms/{vm_id}/files" => &["filename"],
        "/v1/vms/{vm_id}/serial-log" => &["tail_lines"],
        _ => &[],
    }
}

fn is_invalid_vm_id(vm_id: &str) -> bool {
    vm_id == "." || vm_id == ".."
}

fn required(value: Option<String>) -> Result<String, ApiError> {
    value.ok_or_else(|| ApiError::internal("missing path parameter: vm_id"))
}
