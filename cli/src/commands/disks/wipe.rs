//! Guarded wipe of a whole disk.

use core::result::Result as CoreResult;
use core::time::Duration;

use anyhow::{Error as AnyhowError, Result};
use api::error::{ApiError, Code};
use api::provision::disks::{
    Info as DiskInfo, Method as WipeMethod, PreflightCheck, WipePreview, WipeRequest, WipeResult,
};
use api::route::Method as HttpMethod;
use api_http::client::Client;
use clap::{Args as ClapArgs, ValueEnum};
use tui::console::Console;
use tui::style::Role;

use super::preview;
use crate::commands::{Failure, consent};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Wipe method selected on the command line.
#[derive(ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    /// Zero the head and tail of the disk.
    #[default]
    Fast,
    /// Zero the whole disk.
    Zeroes,
}

/// Arguments of the wipe subcommand.
#[derive(ClapArgs)]
pub struct Args {
    /// Kernel name (sda) or device path (/dev/sda).
    pub id: String,
    /// Validate the target and print the plan without writing anything.
    #[arg(long)]
    pub dry_run: bool,
    /// Wipe method.
    #[arg(long, value_enum, default_value_t = Method::Fast)]
    pub method: Method,
    /// Drop partition entries in addition to wiping the disk.
    #[arg(long)]
    pub drop_partition: bool,
    /// Skip the interactive confirmation phrase.
    #[arg(long)]
    pub yes: bool,
    /// Allow wiping the disk that hosts the running system.
    #[arg(long)]
    pub allow_system_disk: bool,
}

/// Validates the target on the server, confirms it and starts the wipe.
pub(crate) async fn handle(client: &mut Client, args: Args, console: &Console) -> Result<()> {
    let preview = request_preview(client, &args, true).await?;

    preview::print(&preview, console)?;

    if let Some(detail) = failed_checks(&preview.checks) {
        return Err(Failure::preflight(detail).into());
    }

    if !args.dry_run {
        console.line(
            Role::Error,
            &format!(
                "WARNING: This will {}",
                preview.message.trim_start_matches("Would ")
            ),
        )?;
    }

    console.info(&preview.message)?;

    if args.dry_run {
        return Ok(());
    }

    let disk = preview
        .disk
        .as_ref()
        .ok_or_else(|| Failure::incomplete("Server did not return the resolved disk"))?;
    let phrase = confirmation(disk);

    consent::require(&phrase, args.yes)?;

    let result = request_preview(client, &args, false).await;

    match result {
        Ok(response) => {
            let message = response.message;
            console.success(&message)?;

            Ok(())
        }
        Err(error) => Err(execute_error(error)),
    }
}

async fn request_preview(
    client: &mut Client,
    args: &Args,
    dry_run: bool,
) -> CoreResult<WipePreview, ApiError> {
    let request_body = WipeRequest {
        disk: args.id.clone(),
        method: wipe_method(args.method),
        drop_partition: args.drop_partition,
        allow_system_disk: args.allow_system_disk,
    };
    let path = if dry_run {
        "/v1/disk-wipes/preview"
    } else {
        "/v1/disk-wipes"
    };
    let request = api_http::client::json_request(HttpMethod::Post, path, &request_body)?;

    if dry_run {
        Ok(client.call(request, REQUEST_TIMEOUT).await?)
    } else {
        let response: WipeResult = client.call(request, REQUEST_TIMEOUT).await?;

        Ok(WipePreview {
            message: response.message,
            disk: None,
            checks: Vec::new(),
        })
    }
}

fn failed_checks(checks: &[PreflightCheck]) -> Option<String> {
    let details: Vec<&str> = checks
        .iter()
        .filter(|check| !check.passed)
        .map(|check| check.detail.as_str())
        .collect();

    (!details.is_empty()).then(|| details.join("; "))
}

fn execute_error(error: ApiError) -> AnyhowError {
    match error.code() {
        Code::FailedPrecondition => Failure::preflight(error.message().to_owned()).into(),
        Code::Internal | Code::Unavailable => {
            Failure::incomplete(error.message().to_owned()).into()
        }
        Code::InvalidRequest
        | Code::Unauthenticated
        | Code::PermissionDenied
        | Code::NotFound
        | Code::MethodNotAllowed
        | Code::AlreadyExists
        | Code::Conflict
        | Code::NotInstalled
        | Code::RequestTooLarge
        | Code::UnsupportedMediaType
        | Code::Unimplemented
        | Code::Timeout => AnyhowError::new(error),
    }
}

fn confirmation(disk: &DiskInfo) -> String {
    format!("WIPE {}", disk.name)
}

const fn wipe_method(value: Method) -> WipeMethod {
    match value {
        Method::Fast => WipeMethod::Fast,
        Method::Zeroes => WipeMethod::Zeroes,
    }
}

#[cfg(test)]
mod tests {
    use core::future::Ready;
    use core::time::Duration;

    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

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

    #[test]
    fn wipe_method_maps_to_api_method() {
        // ARRANGE
        let values = [Method::Fast, Method::Zeroes];

        // ACT
        let mapped = values.map(wipe_method);

        // ASSERT
        assert_eq!(mapped, [WipeMethod::Fast, WipeMethod::Zeroes]);
    }

    #[test]
    fn failed_checks_combine_details() {
        // ARRANGE
        let checks = [
            PreflightCheck {
                name: "read_only".to_owned(),
                passed: true,
                detail: "writable".to_owned(),
            },
            PreflightCheck {
                name: "mounted_partitions".to_owned(),
                passed: false,
                detail: "mounted".to_owned(),
            },
            PreflightCheck {
                name: "muak_partitions".to_owned(),
                passed: false,
                detail: "holds STATE".to_owned(),
            },
        ];

        // ACT
        let detail = failed_checks(&checks);

        // ASSERT
        assert_eq!(detail.as_deref(), Some("mounted; holds STATE"));
    }

    #[test]
    fn execute_error_maps_exit_codes() {
        // ARRANGE
        let preflight = execute_error(ApiError::failed_precondition("blocked"));
        let internal = execute_error(ApiError::internal("write failed"));
        let unavailable = execute_error(ApiError::unavailable("gone"));
        let denied = execute_error(ApiError::permission_denied("no"));

        // ASSERT
        assert_eq!(failure_code(&preflight), Some(3_i32));
        assert_eq!(failure_code(&internal), Some(5_i32));
        assert_eq!(failure_code(&unavailable), Some(5_i32));
        assert_eq!(
            denied.downcast_ref::<ApiError>().map(ApiError::code),
            Some(Code::PermissionDenied)
        );
    }

    #[test]
    fn confirmation_uses_the_resolved_kernel_name() {
        // ARRANGE
        let disk = disk();

        // ACT
        let phrase = confirmation(&disk);

        // ASSERT
        assert_eq!(phrase, "WIPE nvme0n1");
    }

    #[test]
    fn wipe_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }

    #[tokio::test]
    async fn failed_preview_check_exits_as_preflight() {
        // ARRANGE
        let server = MockHttpServer::start(preview_fail_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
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
        let server = MockHttpServer::start(execute_error_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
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
        let server = MockHttpServer::start(execute_ok_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, args(false), &console).await;

        // ASSERT
        result.expect("wipe should succeed");
        server.shutdown().await;
    }

    #[test]
    fn no_checks_means_no_preflight_failure() {
        // ARRANGE
        let checks = [PreflightCheck {
            name: "read_only".to_owned(),
            passed: true,
            detail: "writable".to_owned(),
        }];

        // ACT
        let detail = failed_checks(&checks);

        // ASSERT
        assert!(detail.is_none());
    }
}
