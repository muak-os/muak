//! HTTP handlers for disk listing and wiping.

use anyhow::Error as AnyhowError;
use api::error::ApiError;
use api::provision::disks::{List, Method, WipePreview, WipeRequest, WipeResult};
use api_http::body::Body;
use blockdev::model::Disk;
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};
use tokio::task::JoinError;

use super::super::{checks, inventory};
use crate::disk::guard::Verdict;
use crate::disk::wipe::{Method as WipeMethod, Options};
use crate::{check, disk};

pub(crate) async fn list() -> Result<Response<Body>, ApiError> {
    let disks = disk::list_disks()
        .await
        .map_err(|error| list_error(&error))?;
    let disks = disks.iter().map(inventory::to_disk_info).collect();

    api_http::json::response(StatusCode::OK, &List { disks })
}

pub(crate) async fn preview(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
    let request: WipeRequest = api_http::json::read(req).await?;
    let method = wipe_method(request.method);
    let disks = disk::list_disks()
        .await
        .map_err(|error| list_error(&error))?;
    let verdict = validate_verdict(&disks, &request)?;

    let preview = preview_verdict(&verdict, method, request.drop_partition);

    api_http::json::response(StatusCode::OK, &preview)
}

pub(crate) async fn execute(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
    let request: WipeRequest = api_http::json::read(req).await?;
    let method = wipe_method(request.method);
    let disks = disk::list_disks()
        .await
        .map_err(|error| list_error(&error))?;
    let verdict = validate_verdict(&disks, &request)?;
    enforce_verdict(&verdict)?;

    let target = verdict.target;
    let options = Options {
        method,
        drop_partition: request.drop_partition,
        dry_run: false,
    };
    let result = tokio::task::spawn_blocking(move || disk::wipe::run(&target, options)).await;

    finish_wipe(result)
}

fn validate_verdict(disks: &[Disk], request: &WipeRequest) -> Result<Verdict, ApiError> {
    disk::guard::validate(disks, &request.disk, request.allow_system_disk)
        .map_err(|error| guard_error(&error))
}

fn enforce_verdict(verdict: &Verdict) -> Result<(), ApiError> {
    check::enforce(&verdict.checks).map_err(|error| guard_error(&error))
}

fn preview_verdict(verdict: &Verdict, method: WipeMethod, drop_partition: bool) -> WipePreview {
    let options = Options {
        method,
        drop_partition,
        dry_run: true,
    };

    WipePreview {
        message: disk::wipe::summary(&verdict.target, options),
        disk: Some(inventory::to_disk_info(&verdict.disk)),
        checks: verdict.checks.iter().map(checks::to_api).collect(),
    }
}

fn finish_wipe(
    result: Result<Result<String, AnyhowError>, JoinError>,
) -> Result<Response<Body>, ApiError> {
    let message = match result {
        Ok(Ok(message)) => message,
        Ok(Err(error)) => return Err(ApiError::internal(format!("{error:#}"))),
        Err(error) => return Err(ApiError::internal(format!("Task panicked: {error}"))),
    };

    api_http::json::response(StatusCode::OK, &WipeResult { message })
}

fn list_error(error: &AnyhowError) -> ApiError {
    ApiError::internal(format!("Failed to list disks: {error:#}"))
}

fn guard_error(error: &AnyhowError) -> ApiError {
    ApiError::failed_precondition(format!("{error:#}"))
}

const fn wipe_method(method: Method) -> WipeMethod {
    match method {
        Method::Fast => WipeMethod::Fast,
        Method::Zeroes => WipeMethod::Zeroes,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use api::error::Code;

    use super::*;
    use crate::check::Check;
    use crate::disk::guard::Target;

    fn verdict(checks: Vec<Check>) -> Verdict {
        Verdict {
            target: Target {
                path: "/dev/sda".to_owned(),
                is_system: false,
                partitions: Vec::new(),
            },
            disk: Disk::new(
                "sda".to_owned(),
                PathBuf::from("/dev/sda"),
                1024,
                "Model".to_owned(),
            ),
            checks,
        }
    }

    #[test]
    fn preview_keeps_message_and_checks_when_checks_fail() {
        // ARRANGE
        let verdict = verdict(vec![Check::fail("read_only", "read-only".to_owned())]);

        // ACT
        let preview = preview_verdict(&verdict, WipeMethod::Fast, false);

        // ASSERT
        assert!(preview.message.starts_with("Would wipe /dev/sda"));
        assert_eq!(
            preview.disk.map(|disk| disk.path),
            Some("/dev/sda".to_owned())
        );
        assert_eq!(preview.checks.len(), 1);
        assert!(!preview.checks[0].passed);
    }

    #[test]
    fn guard_errors_are_failed_preconditions() {
        // ARRANGE
        let error = anyhow::anyhow!("disk 'sdz' not found");

        // ACT
        let api_error = guard_error(&error);

        // ASSERT
        assert_eq!(api_error.code(), Code::FailedPrecondition);
        assert!(api_error.message().contains("not found"));
    }

    #[test]
    fn failed_checks_block_execution() {
        // ARRANGE
        let verdict = verdict(vec![Check::fail(
            "muak_partitions",
            "holds STATE".to_owned(),
        )]);

        // ACT
        let error = enforce_verdict(&verdict);

        // ASSERT
        assert_eq!(
            error.err().map(|error| error.code()),
            Some(Code::FailedPrecondition)
        );
    }

    #[test]
    fn preview_unknown_disk_is_a_failed_precondition() {
        // ARRANGE
        let disks = vec![Disk::new(
            "sda".to_owned(),
            PathBuf::from("/dev/sda"),
            1024,
            "Model".to_owned(),
        )];
        let request = WipeRequest {
            disk: "sdz".to_owned(),
            method: Method::Fast,
            drop_partition: false,
            allow_system_disk: false,
        };

        // ACT
        let Err(error) = validate_verdict(&disks, &request) else {
            panic!("unknown disk must fail");
        };

        // ASSERT
        assert_eq!(error.code(), Code::FailedPrecondition);
        assert!(error.message().contains("not found"));
    }

    #[test]
    fn wipe_results_return_messages_and_runtime_failures_are_internal() {
        // ARRANGE
        let success: Result<Result<String, AnyhowError>, JoinError> =
            Ok(Ok("Wiped /dev/sda".to_owned()));
        let failure: Result<Result<String, AnyhowError>, JoinError> =
            Ok(Err(anyhow::anyhow!("write error")));

        // ACT
        let response = finish_wipe(success).expect("wipe success response");
        let Err(error) = finish_wipe(failure) else {
            panic!("wipe failure must error");
        };

        // ASSERT
        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("write error"));
    }

    #[test]
    fn wipe_methods_map_to_domain_methods() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(wipe_method(Method::Fast), WipeMethod::Fast);
        assert_eq!(wipe_method(Method::Zeroes), WipeMethod::Zeroes);
    }
}
