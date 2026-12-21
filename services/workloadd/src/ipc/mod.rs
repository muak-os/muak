//! HTTP/2 JSON handlers for workloadd.

mod upload;
mod vm;

use api::endpoint::Endpoint;
use api::error::ApiError;
use api::route::{Lookup, Service};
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
    let (route, params) = match api::route::resolve_request(req.method().as_str(), &path) {
        Lookup::Found { route, params } if route.service == Service::Vm => (route, params),
        Lookup::Found { .. } | Lookup::NotFound => {
            return Err(ApiError::not_found("route not found"));
        }
        Lookup::MethodNotAllowed => {
            return Err(ApiError::method_not_allowed("method not allowed"));
        }
    };
    let query = Query::parse(req.uri().query(), route.endpoint.allowed_query())?;
    let vm_id = params
        .get("vm_id")
        .map(api_http::query::parse_path_param)
        .transpose()?;
    if vm_id.as_deref().is_some_and(is_invalid_vm_id) {
        return Err(ApiError::invalid_request("invalid vm_id"));
    }

    match route.endpoint {
        Endpoint::VmCreate => vm::create(handle, req).await,
        Endpoint::VmStart => vm::start(handle, required(vm_id)?).await,
        Endpoint::VmStop => vm::stop(handle, required(vm_id)?, req).await,
        Endpoint::VmDelete => vm::delete(handle, required(vm_id)?).await,
        Endpoint::VmGet => vm::get(handle, required(vm_id)?).await,
        Endpoint::VmList => vm::list(handle).await,
        Endpoint::VmUpload => {
            upload::upload_with_limit(handle, required(vm_id)?, &query, req, upload_limit).await
        }
        Endpoint::VmSerialLog => vm::serial_log(handle, required(vm_id)?, &query).await,
        Endpoint::Version
        | Endpoint::AuthCsrSubmit
        | Endpoint::AuthCsrStatus
        | Endpoint::AuthCsrList
        | Endpoint::AuthCsrApprove
        | Endpoint::AuthUserRevoke
        | Endpoint::AuthUserList
        | Endpoint::AuthEnrollmentAck
        | Endpoint::Logs
        | Endpoint::LogsFollow
        | Endpoint::Security
        | Endpoint::Services
        | Endpoint::InstallPlan
        | Endpoint::Install
        | Endpoint::UpdatePrepare
        | Endpoint::UpdateApply
        | Endpoint::UpdateStatus
        | Endpoint::Disks
        | Endpoint::DiskWipePreview
        | Endpoint::DiskWipe
        | Endpoint::Config
        | Endpoint::ConfigDefault
        | Endpoint::ConfigHistory
        | Endpoint::ConfigSnapshot
        | Endpoint::RollbackHistory
        | Endpoint::Reset
        | Endpoint::PowerReboot
        | Endpoint::PowerShutdown
        | Endpoint::ReconcileCatalog
        | Endpoint::ReconcileApply
        | Endpoint::ReconcileList
        | Endpoint::ReconcileGet
        | Endpoint::ReconcileDelete
        | Endpoint::ReconcileStatus
        | Endpoint::ReconcileFinalizers => Err(ApiError::not_found("route not found")),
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

fn is_invalid_vm_id(vm_id: &str) -> bool {
    vm_id == "." || vm_id == ".."
}

fn required(value: Option<String>) -> Result<String, ApiError> {
    value.ok_or_else(|| ApiError::internal("missing path parameter: vm_id"))
}
