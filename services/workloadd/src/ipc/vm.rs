use api::error::ApiError;
use api::vm::{CreateRequest, CreateResponse, List, SerialLog, StopRequest};
use api_http::body::Body;
use api_http::query::Query;
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};

use crate::actor::VmHandle;

pub(super) async fn create(
    handle: &VmHandle,
    req: Request<Incoming>,
) -> Result<Response<Body>, ApiError> {
    let request: CreateRequest = api_http::json::read(req).await?;
    let vm_id = handle
        .create(request.config)
        .await
        .map_err(super::map_actor_error)?;

    api_http::json::response(StatusCode::CREATED, &CreateResponse { vm_id })
}

pub(super) async fn start(handle: &VmHandle, vm_id: String) -> Result<Response<Body>, ApiError> {
    handle.start(vm_id).await.map_err(super::map_actor_error)?;

    Ok(api_http::json::no_content())
}

pub(super) async fn stop(
    handle: &VmHandle,
    vm_id: String,
    req: Request<Incoming>,
) -> Result<Response<Body>, ApiError> {
    let request: StopRequest = api_http::json::read(req).await?;
    handle
        .stop(vm_id, request.force)
        .await
        .map_err(super::map_actor_error)?;

    Ok(api_http::json::no_content())
}

pub(super) async fn delete(handle: &VmHandle, vm_id: String) -> Result<Response<Body>, ApiError> {
    handle.delete(vm_id).await.map_err(super::map_actor_error)?;

    Ok(api_http::json::no_content())
}

pub(super) async fn get(handle: &VmHandle, vm_id: String) -> Result<Response<Body>, ApiError> {
    let info = handle.get(vm_id).await.map_err(super::map_actor_error)?;

    api_http::json::response(StatusCode::OK, &info)
}

pub(super) async fn list(handle: &VmHandle) -> Result<Response<Body>, ApiError> {
    let vms = handle.list().await.map_err(super::map_actor_error)?;

    api_http::json::response(StatusCode::OK, &List { vms })
}

pub(super) async fn serial_log(
    handle: &VmHandle,
    vm_id: String,
    query: &Query,
) -> Result<Response<Body>, ApiError> {
    let tail_lines = parse_tail_lines(query)?;
    let output = handle
        .get_serial_log(vm_id, tail_lines)
        .await
        .map_err(super::map_actor_error)?;

    api_http::json::response(StatusCode::OK, &SerialLog { output })
}

fn parse_tail_lines(query: &Query) -> Result<i64, ApiError> {
    match query.get("tail_lines") {
        None => Ok(0),
        Some(raw) => raw
            .parse::<i64>()
            .map_err(|_error| ApiError::invalid_request(format!("Invalid tail_lines: {raw}"))),
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::path::PathBuf;

    use api::error::Code;
    use api::route::Method as HttpMethod;
    use api::vm::{Config, Disk, DiskUsage, Hypervisor, Info, State};
    use hyper::body::Bytes;
    use hyper::{Request, StatusCode};
    use net_runtime_tokio::Tokio;
    use tokio::net::UnixStream;
    use tokio::sync::{mpsc, oneshot};

    use super::*;
    use crate::actor::{Error as ActorError, VmCommand};

    const TIMEOUT: Duration = Duration::from_secs(2);

    fn sample_config() -> Config {
        Config {
            name: "vm-one".to_owned(),
            cpus: 2,
            memory_mb: 512,
            kernel: "kernel".to_owned(),
            initrd: String::new(),
            cmdline: "console=ttyS0".to_owned(),
            disks: vec![Disk {
                path: "disk0".to_owned(),
                readonly: false,
            }],
            hypervisor: Hypervisor::Firecracker,
            root_disk_size_mb: 1024,
        }
    }

    fn sample_info() -> Info {
        Info {
            vm_id: "vm-1".to_owned(),
            name: "vm-one".to_owned(),
            state: State::Running,
            config: sample_config(),
            pid: 42,
            created_at: 10,
            started_at: 11,
            tap_device: "tap-1".to_owned(),
            mac_address: "02:00:00:00:00:01".to_owned(),
            disk_usage: Some(DiskUsage {
                used_bytes: 10,
                quota_bytes: 100,
                usage_percent: 10.0,
            }),
        }
    }

    async fn handle_one(
        handle: VmHandle,
        request: Request<Incoming>,
    ) -> Result<Response<Body>, ApiError> {
        crate::ipc::handle_request(&handle, request).await
    }

    async fn call(handle: &VmHandle, request: Request<Body>) -> (StatusCode, Vec<u8>) {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let server_handle = handle.clone();
        let server = tokio::spawn(async move {
            let handler = move |req| handle_one(server_handle.clone(), req);
            let _result = api_http::server::serve_connection(server_stream, handler).await;
        });
        let mut client = api_http::client::handshake(client_stream, TIMEOUT)
            .await
            .expect("client handshake");
        let response = client.send(request).await.expect("api response");
        let status = response.status();
        let body = api_http::upload::read_body(response.into_body(), 0x1_0000)
            .await
            .unwrap_or_default();
        server.abort();

        (status, body)
    }

    fn channel_handle(root: PathBuf) -> (VmHandle, mpsc::Receiver<VmCommand>) {
        let (tx, rx) = mpsc::channel(8);

        (VmHandle::new(tx, root), rx)
    }

    fn error_from_body(body: &[u8]) -> ApiError {
        serde_json::from_slice(body).expect("api error json")
    }

    fn reply_error<T>(reply: oneshot::Sender<Result<T, ActorError>>, error: ActorError) {
        let _sent = reply.send(Err(error));
    }

    async fn control_responder(mut rx: mpsc::Receiver<VmCommand>) {
        while let Some(command) = rx.recv().await {
            respond_control(command);
        }
    }

    fn respond_control(command: VmCommand) {
        match command {
            VmCommand::Start { vm_id, reply } | VmCommand::Delete { vm_id, reply } => {
                assert_eq!(vm_id, "vm-1");
                let _sent = reply.send(Ok(()));
            }
            VmCommand::Stop {
                vm_id,
                force,
                reply,
            } => {
                assert_eq!(vm_id, "vm-1");
                assert!(force);
                let _sent = reply.send(Ok(()));
            }
            VmCommand::Create { .. }
            | VmCommand::Get { .. }
            | VmCommand::List { .. }
            | VmCommand::GetSerialLog { .. }
            | VmCommand::UploadFile { .. } => panic!("unexpected command"),
        }
    }

    async fn query_responder(mut rx: mpsc::Receiver<VmCommand>, info: Info, tail_lines: i64) {
        while let Some(command) = rx.recv().await {
            respond_query(command, &info, tail_lines);
        }
    }

    fn respond_query(command: VmCommand, info: &Info, tail_lines: i64) {
        match command {
            VmCommand::Create { config, reply } => {
                assert_eq!(config.name, "vm-one");
                let _sent = reply.send(Ok("vm-1".to_owned()));
            }
            VmCommand::Get { vm_id, reply } => {
                assert_eq!(vm_id, "vm-1");
                let _sent = reply.send(Ok(info.clone()));
            }
            VmCommand::List { reply } => {
                let _sent = reply.send(Ok(vec![info.clone()]));
            }
            VmCommand::GetSerialLog {
                vm_id,
                tail_lines: requested_tail_lines,
                reply,
            } => {
                assert_eq!(vm_id, "vm-1");
                assert_eq!(requested_tail_lines, tail_lines);
                let _sent = reply.send(Ok("boot".to_owned()));
            }
            VmCommand::Start { .. }
            | VmCommand::Stop { .. }
            | VmCommand::Delete { .. }
            | VmCommand::UploadFile { .. } => panic!("unexpected command"),
        }
    }

    async fn error_responder(mut rx: mpsc::Receiver<VmCommand>) {
        while let Some(command) = rx.recv().await {
            respond_error(command);
        }
    }

    fn respond_error(command: VmCommand) {
        match command {
            VmCommand::Create { reply, .. } => reply_error(
                reply,
                ActorError::Internal(anyhow::anyhow!("create failed")),
            ),
            VmCommand::Start { vm_id, reply } => reply_error(reply, start_error(&vm_id)),
            VmCommand::Stop { vm_id, reply, .. } => reply_error(reply, stop_error(&vm_id)),
            VmCommand::Delete { vm_id, reply } => {
                reply_error(
                    reply,
                    ActorError::precondition(format!("cannot delete {vm_id}")),
                );
            }
            VmCommand::Get { vm_id, reply } => {
                reply_error(
                    reply,
                    ActorError::Internal(anyhow::anyhow!("lookup {vm_id} failed")),
                );
            }
            VmCommand::List { reply } => {
                reply_error(reply, ActorError::Internal(anyhow::anyhow!("list failed")));
            }
            VmCommand::GetSerialLog { reply, .. } => {
                reply_error(
                    reply,
                    ActorError::Internal(anyhow::anyhow!("serial failed")),
                );
            }
            VmCommand::UploadFile { .. } => panic!("unexpected upload command"),
        }
    }

    fn start_error(vm_id: &str) -> ActorError {
        if vm_id == "missing" {
            ActorError::not_found(vm_id)
        } else {
            ActorError::precondition(format!("cannot start {vm_id}"))
        }
    }

    fn stop_error(vm_id: &str) -> ActorError {
        if vm_id == "missing" {
            ActorError::not_found(vm_id)
        } else {
            ActorError::conflict("VM is not running")
        }
    }

    #[tokio::test]
    async fn control_handlers_return_no_content() {
        // ARRANGE
        let (handle, rx) = channel_handle(PathBuf::from("/tmp"));
        tokio::spawn(control_responder(rx));
        let start_request = api_http::client::empty_request(HttpMethod::Post, "/v1/vms/vm-1/start")
            .expect("start request");
        let stop_request = api_http::client::json_request(
            HttpMethod::Post,
            "/v1/vms/vm-1/stop",
            &StopRequest { force: true },
        )
        .expect("stop request");
        let delete_request = api_http::client::empty_request(HttpMethod::Delete, "/v1/vms/vm-1")
            .expect("delete request");

        // ACT
        let (start_status, _) = call(&handle, start_request).await;
        let (stop_status, _) = call(&handle, stop_request).await;
        let (delete_status, _) = call(&handle, delete_request).await;

        // ASSERT
        assert_eq!(start_status, StatusCode::NO_CONTENT);
        assert_eq!(stop_status, StatusCode::NO_CONTENT);
        assert_eq!(delete_status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn json_handlers_return_typed_responses() {
        // ARRANGE
        let info = sample_info();
        let (handle, rx) = channel_handle(PathBuf::from("/tmp"));
        tokio::spawn(query_responder(rx, info.clone(), 0));
        let create_request = api_http::client::json_request(
            HttpMethod::Post,
            "/v1/vms",
            &CreateRequest {
                config: sample_config(),
            },
        )
        .expect("create request");
        let get_request =
            api_http::client::empty_request(HttpMethod::Get, "/v1/vms/vm-1").expect("get request");
        let list_request =
            api_http::client::empty_request(HttpMethod::Get, "/v1/vms").expect("list request");
        let log_request = api_http::client::empty_request(
            HttpMethod::Get,
            "/v1/vms/vm-1/serial-log?tail_lines=0",
        )
        .expect("log request");

        // ACT
        let (create_status, create_body) = call(&handle, create_request).await;
        let (get_status, get_body) = call(&handle, get_request).await;
        let (list_status, list_body) = call(&handle, list_request).await;
        let (log_status, log_body) = call(&handle, log_request).await;

        // ASSERT
        assert_eq!(create_status, StatusCode::CREATED);
        assert_eq!(
            serde_json::from_slice::<CreateResponse>(&create_body).expect("create response"),
            CreateResponse {
                vm_id: "vm-1".to_owned()
            }
        );
        assert_eq!(get_status, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<Info>(&get_body).expect("info response"),
            info
        );
        assert_eq!(list_status, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<List>(&list_body).expect("list response"),
            List { vms: vec![info] }
        );
        assert_eq!(log_status, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<SerialLog>(&log_body).expect("serial log response"),
            SerialLog {
                output: "boot".to_owned()
            }
        );
    }

    #[tokio::test]
    async fn actor_error_kinds_map_to_http_codes() {
        // ARRANGE
        let (handle, rx) = channel_handle(PathBuf::from("/tmp"));
        tokio::spawn(error_responder(rx));
        let create_request = api_http::client::json_request(
            HttpMethod::Post,
            "/v1/vms",
            &CreateRequest {
                config: sample_config(),
            },
        )
        .expect("create request");
        let missing_start =
            api_http::client::empty_request(HttpMethod::Post, "/v1/vms/missing/start")
                .expect("request");
        let stop_request = api_http::client::json_request(
            HttpMethod::Post,
            "/v1/vms/conflict/stop",
            &StopRequest { force: false },
        )
        .expect("stop request");
        let delete_request =
            api_http::client::empty_request(HttpMethod::Delete, "/v1/vms/precondition")
                .expect("delete request");
        let get_request = api_http::client::empty_request(HttpMethod::Get, "/v1/vms/internal")
            .expect("get request");
        let log_request =
            api_http::client::empty_request(HttpMethod::Get, "/v1/vms/missing/serial-log")
                .expect("log request");

        // ACT
        let (create_status, create_body) = call(&handle, create_request).await;
        let (missing_status, missing_body) = call(&handle, missing_start).await;
        let (conflict_status, conflict_body) = call(&handle, stop_request).await;
        let (precondition_status, precondition_body) = call(&handle, delete_request).await;
        let (internal_status, internal_body) = call(&handle, get_request).await;
        let (log_status, log_body) = call(&handle, log_request).await;

        // ASSERT
        assert_eq!(create_status.as_u16(), Code::Internal.http_status());
        assert_eq!(error_from_body(&create_body).code(), Code::Internal);
        assert_eq!(missing_status.as_u16(), Code::NotFound.http_status());
        assert_eq!(error_from_body(&missing_body).code(), Code::NotFound);
        assert_eq!(conflict_status.as_u16(), Code::Conflict.http_status());
        assert_eq!(error_from_body(&conflict_body).code(), Code::Conflict);
        assert_eq!(
            precondition_status.as_u16(),
            Code::FailedPrecondition.http_status()
        );
        assert_eq!(
            error_from_body(&precondition_body).code(),
            Code::FailedPrecondition
        );
        assert_eq!(internal_status.as_u16(), Code::Internal.http_status());
        assert_eq!(error_from_body(&internal_body).code(), Code::Internal);
        assert_eq!(log_status.as_u16(), Code::Internal.http_status());
        assert_eq!(error_from_body(&log_body).code(), Code::Internal);
    }

    #[tokio::test]
    async fn kvm_unavailable_returns_failed_precondition_before_lookup() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let runtime = Tokio::new().expect("runtime");
        let handle = crate::actor::start_vm(
            runtime,
            "br0".to_owned(),
            false,
            false,
            dir.path().to_path_buf(),
        );
        let request = api_http::client::empty_request(HttpMethod::Post, "/v1/vms/missing/start")
            .expect("request");

        // ACT
        let (status, body) = call(&handle, request).await;

        // ASSERT
        assert_eq!(status.as_u16(), Code::FailedPrecondition.http_status());
        let error = error_from_body(&body);
        assert_eq!(error.code(), Code::FailedPrecondition);
        assert!(error.message().contains("KVM"));
    }

    #[tokio::test]
    async fn serial_log_query_defaults_to_zero_and_accepts_negative_tail_lines() {
        // ARRANGE
        let info = sample_info();
        let (default_handle, default_rx) = channel_handle(PathBuf::from("/tmp"));
        tokio::spawn(query_responder(default_rx, info.clone(), 0));
        let (negative_handle, negative_rx) = channel_handle(PathBuf::from("/tmp"));
        tokio::spawn(query_responder(negative_rx, info, -1));
        let default_request =
            api_http::client::empty_request(HttpMethod::Get, "/v1/vms/vm-1/serial-log")
                .expect("default log request");
        let negative_request = api_http::client::empty_request(
            HttpMethod::Get,
            "/v1/vms/vm-1/serial-log?tail_lines=-1",
        )
        .expect("negative log request");

        // ACT
        let (default_status, default_body) = call(&default_handle, default_request).await;
        let (negative_status, negative_body) = call(&negative_handle, negative_request).await;

        // ASSERT
        assert_eq!(default_status, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<SerialLog>(&default_body).expect("serial log response"),
            SerialLog {
                output: "boot".to_owned()
            }
        );
        assert_eq!(negative_status, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<SerialLog>(&negative_body).expect("serial log response"),
            SerialLog {
                output: "boot".to_owned()
            }
        );
    }

    #[tokio::test]
    async fn lifecycle_rejects_dot_vm_id_before_dispatch() {
        // ARRANGE
        let (tx, rx) = mpsc::channel(1);
        drop(rx);
        let handle = VmHandle::new(tx, PathBuf::from("/tmp"));
        let dot_start = api_http::client::empty_request(HttpMethod::Post, "/v1/vms/../start")
            .expect("start request");
        let encoded_start =
            api_http::client::empty_request(HttpMethod::Post, "/v1/vms/%2E%2E/start")
                .expect("encoded start request");
        let dot_delete = api_http::client::empty_request(HttpMethod::Delete, "/v1/vms/..")
            .expect("delete request");

        // ACT
        let (dot_status, dot_body) = call(&handle, dot_start).await;
        let (encoded_status, encoded_body) = call(&handle, encoded_start).await;
        let (delete_status, delete_body) = call(&handle, dot_delete).await;

        // ASSERT
        assert_eq!(dot_status.as_u16(), Code::InvalidRequest.http_status());
        assert_eq!(error_from_body(&dot_body).code(), Code::InvalidRequest);
        assert_eq!(encoded_status.as_u16(), Code::InvalidRequest.http_status());
        assert_eq!(error_from_body(&encoded_body).code(), Code::InvalidRequest);
        assert_eq!(delete_status.as_u16(), Code::InvalidRequest.http_status());
        assert_eq!(error_from_body(&delete_body).code(), Code::InvalidRequest);
    }

    #[tokio::test]
    async fn route_query_path_and_body_validation_is_strict() {
        // ARRANGE
        let (tx, _rx) = mpsc::channel(1);
        let handle = VmHandle::new(tx, PathBuf::from("/tmp"));
        let unknown = api_http::client::empty_request(HttpMethod::Get, "/v1/unknown")
            .expect("unknown request");
        let wrong_method =
            api_http::client::empty_request(HttpMethod::Delete, "/v1/vms").expect("wrong method");
        let missing_json = api_http::client::raw_request(
            HttpMethod::Post,
            "/v1/vms",
            "text/plain",
            Body::Full(Bytes::from_static(b"{}")),
        )
        .expect("missing json");
        let bad_path = api_http::client::empty_request(HttpMethod::Post, "/v1/vms/bad%20id/start")
            .expect("bad path");
        let bad_query =
            api_http::client::empty_request(HttpMethod::Get, "/v1/vms/a/serial-log?tail_lines=abc")
                .expect("bad query");
        let unknown_query =
            api_http::client::empty_request(HttpMethod::Get, "/v1/vms?v=1").expect("unknown query");

        // ACT
        let (unknown_status, unknown_body) = call(&handle, unknown).await;
        let (method_status, method_body) = call(&handle, wrong_method).await;
        let (json_status, json_body) = call(&handle, missing_json).await;
        let (path_status, path_body) = call(&handle, bad_path).await;
        let (query_status, query_body) = call(&handle, bad_query).await;
        let (unknown_query_status, unknown_query_body) = call(&handle, unknown_query).await;

        // ASSERT
        assert_eq!(unknown_status.as_u16(), Code::NotFound.http_status());
        assert_eq!(error_from_body(&unknown_body).code(), Code::NotFound);
        assert_eq!(method_status.as_u16(), Code::MethodNotAllowed.http_status());
        assert_eq!(error_from_body(&method_body).code(), Code::MethodNotAllowed);
        assert_eq!(
            json_status.as_u16(),
            Code::UnsupportedMediaType.http_status()
        );
        assert_eq!(
            error_from_body(&json_body).code(),
            Code::UnsupportedMediaType
        );
        assert_eq!(path_status.as_u16(), Code::InvalidRequest.http_status());
        assert_eq!(error_from_body(&path_body).code(), Code::InvalidRequest);
        assert_eq!(query_status.as_u16(), Code::InvalidRequest.http_status());
        assert_eq!(error_from_body(&query_body).code(), Code::InvalidRequest);
        assert_eq!(
            unknown_query_status.as_u16(),
            Code::InvalidRequest.http_status()
        );
        assert_eq!(
            error_from_body(&unknown_query_body).code(),
            Code::InvalidRequest
        );
    }
}
