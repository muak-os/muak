//! Integration tests for raw HTTP/2 file uploads.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Pending;
    use core::time::Duration;
    use std::io::Write as _;

    use anyhow::Error as AnyhowError;
    use api::error::{ApiError, Code};
    use api::vm::UploadResponse;
    use api_http::body::Body as ResponseBody;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::client::upload::{send_with_timeout, upload};
    use tempfile::NamedTempFile;

    use crate::common::http::MockHttpServer;

    const FILE_BYTES: &[u8] = b"kernel-payload";
    const EXPECTED_QUERY: &str = "filename=my%20file%2Ebin";
    const EXPECTED_PATH: &str = "/run/ephemeral/workloadd/vm-1/my file.bin";

    fn upload_file() -> NamedTempFile {
        let mut file = NamedTempFile::new().expect("temp file");
        file.write_all(FILE_BYTES).expect("write temp file");

        file
    }

    async fn success_handler(
        request: Request<Incoming>,
    ) -> Result<Response<ResponseBody>, ApiError> {
        if request.method().as_str() != "PUT" || request.uri().path() != "/v1/vms/vm-1/files" {
            return Err(ApiError::invalid_request("unexpected path or method"));
        }
        if request.uri().query() != Some(EXPECTED_QUERY) {
            return Err(ApiError::invalid_request("unexpected filename query"));
        }
        let content_type = request
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if content_type != "application/octet-stream" {
            return Err(ApiError::unsupported_media_type(
                "expected application/octet-stream",
            ));
        }
        let body = api_http::upload::read_body(request.into_body(), 1024).await?;
        if body != FILE_BYTES {
            return Err(ApiError::invalid_request("unexpected raw upload body"));
        }

        api_http::json::response(
            StatusCode::CREATED,
            &UploadResponse {
                path: EXPECTED_PATH.to_owned(),
            },
        )
    }

    async fn error_handler(request: Request<Incoming>) -> Result<Response<ResponseBody>, ApiError> {
        let _body = api_http::upload::read_body(request.into_body(), 1024).await?;

        Err(ApiError::not_found("VM directory not found"))
    }

    fn stalled_handler(
        _request: Request<Incoming>,
    ) -> Pending<Result<Response<ResponseBody>, ApiError>> {
        core::future::pending()
    }

    fn find_api_error(error: &AnyhowError) -> &ApiError {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("context-wrapped API error")
    }

    #[tokio::test]
    async fn upload_sends_raw_file_body_with_encoded_query_and_parses_response() {
        // ARRANGE
        let file = upload_file();
        let path = file.path().to_str().expect("temp path").to_owned();
        let server = MockHttpServer::start(success_handler);
        let mut client = server.connect().await;

        // ACT
        let uploaded = upload(&mut client, &path, "vm-1", Some("my file.bin")).await;

        // ASSERT
        assert_eq!(uploaded.expect("upload should succeed"), EXPECTED_PATH);
        server.shutdown().await;
    }

    #[tokio::test]
    async fn upload_propagates_api_errors() {
        // ARRANGE
        let file = upload_file();
        let path = file.path().to_str().expect("temp path").to_owned();
        let server = MockHttpServer::start(error_handler);
        let mut client = server.connect().await;

        // ACT
        let error = upload(&mut client, &path, "vm-1", Some("kernel"))
            .await
            .expect_err("upload must fail");

        // ASSERT
        let api_error = find_api_error(&error);
        assert_eq!(api_error.code(), Code::NotFound);
        assert!(api_error.message().contains("VM directory not found"));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn upload_timeout_maps_to_api_timeout() {
        // ARRANGE
        let file = upload_file();
        let path = file.path().to_str().expect("temp path").to_owned();
        let server = MockHttpServer::start(stalled_handler);
        let mut client = server.connect().await;

        // ACT
        let error = send_with_timeout(
            &mut client,
            &path,
            "vm-1",
            Some("kernel"),
            Duration::from_millis(20),
        )
        .await
        .expect_err("stalled upload must time out");

        // ASSERT
        assert_eq!(find_api_error(&error).code(), Code::Timeout);
        drop(server);
    }
}
