//! Integration tests for the `disks wipe` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use anyhow::Error as AnyhowError;
    use api::error::ApiError;
    use api::provision::disks::{Info as DiskInfo, PreflightCheck, WipePreview, WipeResult};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::disks::wipe::{Args, Method, handle};
    use muakctl::commands::failure::Failure;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn disk() -> DiskInfo {
        DiskInfo {
            name: "nvme0n1".to_owned(),
            path: "/dev/nvme0n1".to_owned(),
            size_bytes: 1024,
            model: "Model".to_owned(),
            removable: false,
            read_only: false,
            partitions: Vec::new(),
            serial: String::new(),
            wwid: String::new(),
            bus_path: String::new(),
            subsystem: String::new(),
            rotational: false,
            cdrom: false,
            symlinks: Vec::new(),
            is_system: false,
        }
    }

    fn args(dry_run: bool) -> Args {
        Args {
            id: "/dev/nvme0n1".to_owned(),
            dry_run,
            method: Method::Fast,
            drop_partition: false,
            yes: true,
            allow_system_disk: false,
        }
    }

    fn failure_code(error: &AnyhowError) -> Option<i32> {
        error.downcast_ref::<Failure>().map(Failure::code)
    }

    fn preview_preview(failed: bool) -> WipePreview {
        WipePreview {
            message: "Would wipe /dev/nvme0n1".to_owned(),
            disk: Some(disk()),
            checks: vec![PreflightCheck {
                name: "read_only".to_owned(),
                passed: !failed,
                detail: if failed { "read-only" } else { "writable" }.to_owned(),
            }],
        }
    }

    fn preview_fail_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("POST", "/v1/disk-wipes/preview") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &preview_preview(true),
            )),
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    fn execute_error_handler(
        request: Request<Incoming>,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("POST", "/v1/disk-wipes/preview") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &preview_preview(false),
            )),
            ("POST", "/v1/disk-wipes") => {
                core::future::ready(Err(ApiError::internal("disk error")))
            }
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    fn execute_ok_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("POST", "/v1/disk-wipes/preview") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &preview_preview(false),
            )),
            ("POST", "/v1/disk-wipes") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &WipeResult {
                    message: "Wiped /dev/nvme0n1".to_owned(),
                },
            )),
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    #[tokio::test]
    async fn failed_preview_check_exits_as_preflight() {
        // ARRANGE
        let server = MockHttpServer::start(preview_fail_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, args(true), &console)
            .await
            .expect_err("failed check must stop");

        // ASSERT
        assert_eq!(failure_code(&error), Some(3_i32));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn execute_failures_map_to_incomplete_after_consent() {
        // ARRANGE
        let server = MockHttpServer::start(execute_error_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, args(false), &console)
            .await
            .expect_err("runtime wipe failure must be incomplete");

        // ASSERT
        assert_eq!(failure_code(&error), Some(5_i32));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn execute_success_prints_result_message() {
        // ARRANGE
        let server = MockHttpServer::start(execute_ok_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, args(false), &console).await;

        // ASSERT
        result.expect("wipe should succeed");
        server.shutdown().await;
    }
}
