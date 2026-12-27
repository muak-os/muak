//! Guarded wipe of a whole disk.

use core::result::Result as CoreResult;
use core::time::Duration;

use anyhow::{Error as AnyhowError, Result};
use api::error::{ApiError, Code};
use api::provision::disks::{
    Info as DiskInfo, Method as WipeMethod, PreflightCheck, WipePreview, WipeRequest, WipeResult,
};
use api_http::client::{Client, disks};
use clap::{Args as ClapArgs, ValueEnum};
use tui::console::Console;
use tui::style::Role;

use super::preview;
use crate::client::connection::Connection;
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
///
/// # Errors
///
/// Returns an error when validation, consent, or the wipe request fails.
pub async fn handle(connection: &mut Connection, args: Args, console: &Console) -> Result<()> {
    let client = connection.connect().await?;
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

    let client = connection.connect().await.map_err(connect_error)?;
    let response = request_preview(client, &args, false)
        .await
        .map_err(execute_error)?;

    console.success(&response.message)?;

    Ok(())
}

async fn request_preview(
    client: &mut Client,
    args: &Args,
    dry_run: bool,
) -> CoreResult<WipePreview, ApiError> {
    let body = WipeRequest {
        disk: args.id.clone(),
        method: wipe_method(args.method),
        drop_partition: args.drop_partition,
        allow_system_disk: args.allow_system_disk,
    };

    if dry_run {
        Ok(disks::preview_wipe(client, &body, REQUEST_TIMEOUT).await?)
    } else {
        let response: WipeResult = disks::wipe(client, &body, REQUEST_TIMEOUT).await?;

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

fn connect_error(error: AnyhowError) -> AnyhowError {
    match error.downcast::<ApiError>() {
        Ok(api_error) => execute_error(api_error),
        Err(error) => Failure::incomplete(format!("{error:#}")).into(),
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
    use core::time::Duration;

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

    fn failure_code(error: &AnyhowError) -> Option<i32> {
        error.downcast_ref::<Failure>().map(Failure::code)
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
    fn post_consent_connect_failures_map_to_incomplete() {
        // ARRANGE
        let unavailable = AnyhowError::new(ApiError::unavailable("connect failed"));
        let missing = anyhow::anyhow!("Client credentials are required");

        // ACT
        let unavailable = connect_error(unavailable);
        let missing = connect_error(missing);

        // ASSERT
        assert_eq!(failure_code(&unavailable), Some(5_i32));
        assert_eq!(unavailable.to_string(), "connect failed");
        assert_eq!(failure_code(&missing), Some(5_i32));
        assert_eq!(missing.to_string(), "Client credentials are required");
    }

    #[test]
    fn wipe_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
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
