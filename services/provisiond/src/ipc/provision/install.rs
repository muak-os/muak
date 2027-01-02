//! HTTP handlers for install planning and execution.

use anyhow::Error as AnyhowError;
use api::error::ApiError;
use api::provision::install::{Event, PlanRequest, Request as InstallRequest};
use api_http::body::Body;
use config::system::Config;
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};

use crate::install::pki::InstallResult;
use crate::{install, streaming};

pub(crate) async fn plan(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
    let request: PlanRequest = api_http::json::read(req).await?;
    let config = parse_config(&request.config)?;

    let plan = install::plan::resolve(&config, request.force, request.allow_system_disk)
        .await
        .map_err(|error| plan_error(&error))?;

    api_http::json::response(StatusCode::OK, &super::super::plan::to_api(&plan))
}

pub(crate) async fn run(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
    let request: InstallRequest = api_http::json::read(req).await?;

    if request.csr.is_empty() {
        return Err(ApiError::invalid_request("CSR is required"));
    }

    let config = parse_config(&request.config)?;
    let server_name = config.host.name.clone();
    let force = request.force;
    let allow_system_disk = request.allow_system_disk;
    let csr = request.csr;

    let response = streaming::stream(
        move |progress_tx| async move {
            install::run(force, allow_system_disk, &config, &csr, progress_tx).await
        },
        move |result| {
            let succeeded = result.is_ok();
            let event = install_event(result, server_name);
            if succeeded {
                crate::power::reboot(1);
            }

            event
        },
    );

    Ok(response)
}

fn parse_config(raw: &str) -> Result<Config, ApiError> {
    let config: Config = config::system::parse_from_str(raw)
        .map_err(|error| ApiError::invalid_request(format!("Invalid config: {error}")))?;

    config.validate_for_install().map_err(|error| {
        ApiError::invalid_request(format!("Invalid config for install: {error}"))
    })?;

    Ok(config)
}

fn plan_error(error: &AnyhowError) -> ApiError {
    ApiError::failed_precondition(format!("{error:#}"))
}

fn install_event(result: Result<InstallResult, AnyhowError>, server_name: String) -> Event {
    match result {
        Ok(result) => Event::Completed {
            ca_pem: result.ca_pem,
            client_cert_pem: result.admin_cert_pem,
            server_name,
        },
        Err(error) => Event::Failed {
            error: ApiError::internal(format!("{error:#}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

    #[test]
    fn invalid_config_is_an_invalid_request() {
        // ARRANGE
        let raw = "not a config";

        // ACT
        let error = parse_config(raw).expect_err("invalid config must fail");

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
    }

    #[test]
    fn plan_refusal_is_a_failed_precondition() {
        // ARRANGE
        let refusal = anyhow::anyhow!("Disk '/dev/sda' hosts the running system");

        // ACT
        let error = plan_error(&refusal);

        // ASSERT
        assert_eq!(error.code(), Code::FailedPrecondition);
        assert!(error.message().contains("hosts the running system"));
    }

    #[test]
    fn install_result_maps_to_a_completed_terminal_event() {
        // ARRANGE
        let result = Ok(InstallResult {
            ca_pem: "ca".to_owned(),
            admin_cert_pem: "cert".to_owned(),
        });

        // ACT
        let event = install_event(result, "muak".to_owned());

        // ASSERT
        assert_eq!(
            event,
            Event::Completed {
                ca_pem: "ca".to_owned(),
                client_cert_pem: "cert".to_owned(),
                server_name: "muak".to_owned(),
            }
        );
    }

    #[test]
    fn install_error_maps_to_a_failed_terminal_event() {
        // ARRANGE
        let result = Err(anyhow::anyhow!("partition failed"));

        // ACT
        let event = install_event(result, "muak".to_owned());

        // ASSERT
        let Event::Failed { error } = event else {
            panic!("install error must be a failed event");
        };
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("partition failed"));
    }
}
