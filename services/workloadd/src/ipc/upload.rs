use api::error::ApiError;
use api::vm::UploadResponse;
use api_http::Body;
use api_http::query::Query;
use hyper::body::Incoming;
use hyper::header::CONTENT_TYPE;
use hyper::{Request, Response, StatusCode};

use super::map_actor_error;
use crate::actor::VmHandle;

pub(super) async fn upload_with_limit(
    handle: &VmHandle,
    vm_id: String,
    query: &Query,
    req: Request<Incoming>,
    limit: u64,
) -> Result<Response<Body>, ApiError> {
    let safe = filename(query)?;
    ensure_content_type(&req)?;
    ensure_vm_dir(handle, &vm_id)?;
    let body = api_http::upload::read_body(req.into_body(), limit).await;

    store_upload(handle, &vm_id, &safe, body).await
}

async fn store_upload(
    handle: &VmHandle,
    vm_id: &str,
    filename: &str,
    body: Result<Vec<u8>, ApiError>,
) -> Result<Response<Body>, ApiError> {
    let data = body?;
    let path = handle
        .upload_file(filename, data, vm_id)
        .await
        .map_err(map_actor_error)?;

    api_http::json_response(StatusCode::CREATED, &UploadResponse { path })
}

fn filename(query: &Query) -> Result<String, ApiError> {
    let name = query
        .get("filename")
        .filter(|name| !name.is_empty())
        .ok_or_else(|| ApiError::invalid_request("filename query parameter is required"))?;
    let safe = sanitize(name);
    if safe.is_empty() || safe == "." || safe == ".." {
        return Err(ApiError::invalid_request("invalid filename"));
    }

    Ok(safe)
}

fn sanitize(filename: &str) -> String {
    filename.replace(['/', '\\', '\0'], "_")
}

fn ensure_content_type(req: &Request<Incoming>) -> Result<(), ApiError> {
    let content_type = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if content_type != "application/octet-stream" {
        return Err(ApiError::unsupported_media_type(
            "expected application/octet-stream",
        ));
    }

    Ok(())
}

fn ensure_vm_dir(handle: &VmHandle, vm_id: &str) -> Result<(), ApiError> {
    if !handle.workload_dir().join(vm_id).exists() {
        return Err(ApiError::not_found("VM directory not found"));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::path::{Path, PathBuf};

    use api::error::Code;
    use api::route::Method as HttpMethod;
    use api::vm::UploadResponse;
    use api_http::client;
    use hyper::body::Bytes;
    use hyper::{Request, StatusCode};
    use tokio::net::UnixStream;
    use tokio::sync::mpsc;

    use super::*;
    use crate::actor::VmCommand;

    const TIMEOUT: Duration = Duration::from_secs(2);

    async fn handle_with_limit_one(
        handle: VmHandle,
        request: Request<Incoming>,
        limit: u64,
    ) -> Result<Response<Body>, ApiError> {
        crate::ipc::handle_with_limit(&handle, request, limit).await
    }

    async fn call_with_limit(
        handle: &VmHandle,
        request: Request<Body>,
        limit: u64,
    ) -> (StatusCode, Vec<u8>) {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let server_handle = handle.clone();
        let server = tokio::spawn(async move {
            let handler = move |req| handle_with_limit_one(server_handle.clone(), req, limit);
            let _result = api_http::server::serve_connection(server_stream, handler).await;
        });
        let mut client = client::handshake(client_stream, TIMEOUT)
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

    async fn actor_handle(root: &Path) -> VmHandle {
        let runtime = net_runtime_tokio::Tokio::new().expect("runtime");

        crate::actor::start_vm(runtime, "br0".to_owned(), true, false, root.to_path_buf()).await
    }

    fn dummy_handle(root: PathBuf) -> (VmHandle, mpsc::Receiver<VmCommand>) {
        let (tx, rx) = mpsc::channel(1);

        (VmHandle::new(tx, root), rx)
    }

    fn error_from_body(body: &[u8]) -> ApiError {
        serde_json::from_slice(body).expect("api error json")
    }

    async fn assert_invalid_request(handle: &VmHandle, request: Request<Body>) {
        let (status, body) = call_with_limit(handle, request, 1024).await;
        assert_eq!(status.as_u16(), Code::InvalidRequest.http_status());
        assert_eq!(error_from_body(&body).code(), Code::InvalidRequest);
    }

    fn upload_request(
        path: &str,
        content_type: &'static str,
        body: &'static [u8],
    ) -> Request<Body> {
        client::raw_request(
            HttpMethod::Put,
            path,
            content_type,
            Body::Full(Bytes::from_static(body)),
        )
        .expect("upload request")
    }

    #[tokio::test]
    async fn upload_rejects_dot_vm_id_path_traversal() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let workload_dir = dir.path().join("workloads");
        std::fs::create_dir_all(&workload_dir).expect("workload dir");
        let handle = actor_handle(&workload_dir).await;
        let dot_dot = upload_request(
            "/v1/vms/../files?filename=escaped.bin",
            "application/octet-stream",
            b"payload",
        );
        let encoded_dot_dot = upload_request(
            "/v1/vms/%2E%2E/files?filename=escaped.bin",
            "application/octet-stream",
            b"payload",
        );
        let dot = upload_request(
            "/v1/vms/./files?filename=inside.bin",
            "application/octet-stream",
            b"payload",
        );
        let parent_target = dir.path().join("escaped.bin");
        let workload_target = workload_dir.join("inside.bin");

        // ACT
        assert_invalid_request(&handle, dot_dot).await;
        assert_invalid_request(&handle, encoded_dot_dot).await;
        assert_invalid_request(&handle, dot).await;

        // ASSERT
        assert!(!parent_target.exists());
        assert!(!workload_target.exists());
    }

    #[tokio::test]
    async fn upload_rejects_dot_and_empty_filenames() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let vm_dir = dir.path().join("vm-1");
        std::fs::create_dir_all(&vm_dir).expect("vm dir");
        let handle = actor_handle(dir.path()).await;
        let dot = upload_request(
            "/v1/vms/vm-1/files?filename=.",
            "application/octet-stream",
            b"payload",
        );
        let dot_dot = upload_request(
            "/v1/vms/vm-1/files?filename=..",
            "application/octet-stream",
            b"payload",
        );
        let encoded_dot_dot = upload_request(
            "/v1/vms/vm-1/files?filename=%2E%2E",
            "application/octet-stream",
            b"payload",
        );
        let empty = upload_request(
            "/v1/vms/vm-1/files?filename=",
            "application/octet-stream",
            b"payload",
        );

        // ACT
        assert_invalid_request(&handle, dot).await;
        assert_invalid_request(&handle, dot_dot).await;
        assert_invalid_request(&handle, encoded_dot_dot).await;
        assert_invalid_request(&handle, empty).await;

        // ASSERT
        assert!(
            std::fs::read_dir(&vm_dir)
                .expect("read vm dir")
                .next()
                .is_none()
        );
    }

    #[test]
    fn sanitize_replaces_path_separators_and_nul_only() {
        // ARRANGE
        let cases = [
            ("kernel", "kernel"),
            ("sub/my file.bin", "sub_my file.bin"),
            ("..\\..\\kernel", ".._.._kernel"),
            ("bad\0name", "bad_name"),
            ("/", "_"),
        ];

        // ACT
        let sanitized = cases.map(|(input, _)| sanitize(input));
        let expected = cases.map(|(_, expected)| expected.to_owned());

        // ASSERT
        assert_eq!(sanitized, expected);
    }

    #[test]
    fn filename_rejects_empty_and_dot_segments_after_sanitization() {
        // ARRANGE
        let allowed = ["filename"];
        let dot = Query::parse(Some("filename=."), &allowed).expect("dot query");
        let dot_dot = Query::parse(Some("filename=.."), &allowed).expect("dotdot query");
        let empty = Query::parse(Some("filename="), &allowed).expect("empty query");
        let nested = Query::parse(Some("filename=..%2Fkernel"), &allowed).expect("nested query");

        // ACT
        let dot_error = filename(&dot).expect_err("dot must be rejected");
        let dot_dot_error = filename(&dot_dot).expect_err("dotdot must be rejected");
        let empty_error = filename(&empty).expect_err("empty must be rejected");
        let nested_name = filename(&nested).expect("nested filename must be sanitized");

        // ASSERT
        assert_eq!(dot_error.code(), Code::InvalidRequest);
        assert_eq!(dot_dot_error.code(), Code::InvalidRequest);
        assert_eq!(empty_error.code(), Code::InvalidRequest);
        assert_eq!(nested_name, ".._kernel");
    }

    #[tokio::test]
    async fn upload_success_sanitizes_filename_and_writes_file_contents() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let vm_dir = dir.path().join("vm-1");
        std::fs::create_dir_all(&vm_dir).expect("vm dir");
        let handle = actor_handle(dir.path()).await;
        let request = upload_request(
            "/v1/vms/vm-1/files?filename=sub%2Fmy%20file.bin",
            "application/octet-stream",
            b"payload",
        );
        let expected_path = vm_dir.join("sub_my file.bin");

        // ACT
        let (status, body) = call_with_limit(&handle, request, 1024).await;

        // ASSERT
        assert_eq!(status, StatusCode::CREATED);
        let response: UploadResponse = serde_json::from_slice(&body).expect("upload response");
        assert_eq!(response.path, expected_path.to_string_lossy());
        assert_eq!(
            std::fs::read(&expected_path).expect("uploaded file"),
            b"payload"
        );
    }

    #[tokio::test]
    async fn upload_rejects_invalid_query_path_and_content_type() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let (handle, _rx) = dummy_handle(dir.path().to_path_buf());
        let missing_filename =
            upload_request("/v1/vms/vm-1/files", "application/octet-stream", b"data");
        let empty_filename = upload_request(
            "/v1/vms/vm-1/files?filename=",
            "application/octet-stream",
            b"data",
        );
        let unknown_query = upload_request(
            "/v1/vms/vm-1/files?filename=kernel&other=1",
            "application/octet-stream",
            b"data",
        );
        let duplicate_query = upload_request(
            "/v1/vms/vm-1/files?filename=a&filename=b",
            "application/octet-stream",
            b"data",
        );
        let malformed_escape = upload_request(
            "/v1/vms/vm-1/files?filename=%ZZ",
            "application/octet-stream",
            b"data",
        );
        let invalid_path = upload_request(
            "/v1/vms/bad%2Fid/files?filename=kernel",
            "application/octet-stream",
            b"data",
        );
        let malformed_path = upload_request(
            "/v1/vms/bad%ZZ/files?filename=kernel",
            "application/octet-stream",
            b"data",
        );
        let wrong_content_type = upload_request(
            "/v1/vms/vm-1/files?filename=kernel",
            "application/json",
            b"data",
        );

        // ACT
        assert_invalid_request(&handle, missing_filename).await;
        assert_invalid_request(&handle, empty_filename).await;
        assert_invalid_request(&handle, unknown_query).await;
        assert_invalid_request(&handle, duplicate_query).await;
        assert_invalid_request(&handle, malformed_escape).await;
        assert_invalid_request(&handle, invalid_path).await;
        assert_invalid_request(&handle, malformed_path).await;
        let (content_status, content_body) =
            call_with_limit(&handle, wrong_content_type, 1024).await;

        // ASSERT
        assert_eq!(
            content_status.as_u16(),
            Code::UnsupportedMediaType.http_status()
        );
        assert_eq!(
            error_from_body(&content_body).code(),
            Code::UnsupportedMediaType
        );
    }

    #[tokio::test]
    async fn upload_missing_vm_directory_returns_404() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let (handle, _rx) = dummy_handle(dir.path().to_path_buf());
        let request = upload_request(
            "/v1/vms/vm-1/files?filename=kernel",
            "application/octet-stream",
            b"data",
        );

        // ACT
        let (status, body) = call_with_limit(&handle, request, 1024).await;

        // ASSERT
        assert_eq!(status.as_u16(), Code::NotFound.http_status());
        assert_eq!(error_from_body(&body).code(), Code::NotFound);
    }

    #[tokio::test]
    async fn upload_over_limit_returns_413_and_leaves_existing_file_intact() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let vm_dir = dir.path().join("vm-1");
        std::fs::create_dir_all(&vm_dir).expect("vm dir");
        let destination = vm_dir.join("kernel");
        std::fs::write(&destination, b"original").expect("write existing");
        let handle = actor_handle(dir.path()).await;
        let request = upload_request(
            "/v1/vms/vm-1/files?filename=kernel",
            "application/octet-stream",
            b"12345",
        );

        // ACT
        let (status, body) = call_with_limit(&handle, request, 4).await;

        // ASSERT
        assert_eq!(status.as_u16(), Code::RequestTooLarge.http_status());
        assert_eq!(error_from_body(&body).code(), Code::RequestTooLarge);
        assert_eq!(
            std::fs::read(&destination).expect("existing file"),
            b"original"
        );
    }

    async fn handle_and_record(
        handle: VmHandle,
        request: Request<Incoming>,
        limit: u64,
        result_tx: mpsc::Sender<Result<StatusCode, Code>>,
    ) -> Result<Response<Body>, ApiError> {
        let result = handle_with_limit_one(handle, request, limit).await;
        let outcome = result
            .as_ref()
            .map(Response::status)
            .map_err(ApiError::code);
        let _sent = result_tx.send(outcome).await;

        result
    }

    async fn call_expecting_server_result(
        handle: &VmHandle,
        request: Request<Body>,
        limit: u64,
    ) -> Result<StatusCode, Code> {
        let (client_stream, server_stream) = UnixStream::pair().expect("unix pair");
        let (result_tx, mut result_rx) = mpsc::channel(1);
        let handler_handle = handle.clone();
        let handler = move |req: Request<Incoming>| {
            let handle = handler_handle.clone();
            let result_tx = result_tx.clone();

            handle_and_record(handle, req, limit, result_tx)
        };
        let server = tokio::spawn(async move {
            let _result = api_http::server::serve_connection(server_stream, handler).await;
        });
        let mut client = client::handshake(client_stream, TIMEOUT)
            .await
            .expect("client handshake");
        let _sent = client.send(request).await;
        let outcome = tokio::time::timeout(TIMEOUT, result_rx.recv())
            .await
            .expect("handler timed out")
            .expect("handler result");
        server.abort();

        outcome
    }

    #[tokio::test]
    async fn upload_body_read_error_returns_400_and_leaves_existing_file_intact() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let vm_dir = dir.path().join("vm-1");
        std::fs::create_dir_all(&vm_dir).expect("vm dir");
        let destination = vm_dir.join("kernel");
        std::fs::write(&destination, b"original").expect("write existing");
        let unreadable = dir.path().join("directory-as-file");
        std::fs::create_dir_all(&unreadable).expect("directory as file");
        let handle = actor_handle(dir.path()).await;
        let body = Body::File(api_http::body::File::open(&unreadable).expect("open body"));
        let request = client::raw_request(
            HttpMethod::Put,
            "/v1/vms/vm-1/files?filename=kernel",
            "application/octet-stream",
            body,
        )
        .expect("upload request");

        // ACT
        let outcome = call_expecting_server_result(&handle, request, 1024).await;

        // ASSERT
        assert_eq!(
            outcome.map_err(Code::http_status),
            Err(Code::InvalidRequest.http_status())
        );
        assert_eq!(
            std::fs::read(&destination).expect("existing file"),
            b"original"
        );
    }

    #[tokio::test]
    async fn truncated_body_error_returns_400_and_leaves_existing_file_intact() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let vm_dir = dir.path().join("vm-1");
        std::fs::create_dir_all(&vm_dir).expect("vm dir");
        let destination = vm_dir.join("kernel");
        std::fs::write(&destination, b"original").expect("write existing");
        let handle = actor_handle(dir.path()).await;
        let body = Err(ApiError::invalid_request(
            "failed to read request body: truncated",
        ));

        // ACT
        let error = store_upload(&handle, "vm-1", "kernel", body)
            .await
            .err()
            .expect("truncated body must fail");

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert_eq!(error.code().http_status(), 400);
        assert_eq!(
            std::fs::read(&destination).expect("existing file"),
            b"original"
        );
    }
}
