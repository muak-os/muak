//! HTTP handlers for update preparation, application, and status.

use anyhow::Error as AnyhowError;
use api::error::ApiError;
use api::provision::update::{PrepareEvent, PrepareRequest, State, Status};
use api_http::body::Body;
use config::document::BuildSpec;
use config::system::{CONFIG_PATH, Config};
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};
use tokio::task::JoinError;

use crate::update::State as UpdateState;
use crate::{streaming, update};

pub(crate) async fn prepare(
    req: Request<Incoming>,
    installed: bool,
) -> Result<Response<Body>, ApiError> {
    if !installed {
        return Err(super::super::not_installed());
    }

    let author = super::super::extract_author(&req);
    let request: PrepareRequest = api_http::json::read(req).await?;
    let force = request.force;
    let strategy = update::strategy(request.offline);
    let installed_config =
        config::system::config().map_err(|error| ApiError::internal(error.to_string()))?;

    let (inputs, new_config) = match request.config {
        None => {
            let version =
                update::resolve_target(&installed_config.release.version, &request.version)
                    .map_err(|error| ApiError::invalid_request(format!("{error:#}")))?;
            let inputs = BuildSpec {
                registry: installed_config.release.registry.clone(),
                version,
                extensions: installed_config.host.extensions.clone(),
                secureboot: installed_config.host.secureboot,
            };

            (inputs, None)
        }
        Some(raw) => {
            let requested = (!request.version.is_empty()).then_some(request.version.as_str());
            let inputs = config::document::build_spec(&raw, requested)
                .map_err(|error| ApiError::invalid_request(format!("Invalid config: {error:#}")))?;
            check_against_installed(&raw, installed_config)?;
            config::version::check_no_downgrade(&inputs.version, &installed_config.release.version)
                .map_err(|error| ApiError::invalid_request(format!("{error:#}")))?;

            (inputs, Some(raw.into_bytes()))
        }
    };

    let current_config = std::fs::read(CONFIG_PATH).map_err(|error| {
        ApiError::internal(format!("Failed to read the current config: {error}"))
    })?;

    if update::already_current(
        &installed_config.release.version,
        &inputs.version,
        &current_config,
        new_config.as_deref(),
        force,
    ) {
        let event = already_current_event(&inputs.version);

        return Ok(streaming::single(&event));
    }

    let response = streaming::stream(
        move |progress_tx| async move {
            update::build::prepare(&inputs, new_config, &author, strategy, progress_tx).await
        },
        prepare_event,
    );

    Ok(response)
}

pub(crate) async fn apply(update_id: String) -> Result<Response<Body>, ApiError> {
    let result = tokio::task::spawn_blocking(move || update::kexec::run(&update_id)).await;

    apply_result(result)
}

pub(crate) async fn status(update_id: String) -> Result<Response<Body>, ApiError> {
    let status = tokio::task::spawn_blocking(move || update::status(&update_id))
        .await
        .map_err(|error| ApiError::internal(format!("Task failed: {error}")))?;

    if status == UpdateState::Pending {
        update::signal_cli_contact();
    }

    api_http::json::response(StatusCode::OK, &map_status(status))
}

fn map_status(status: UpdateState) -> State {
    match status {
        UpdateState::Unknown => State {
            status: Status::Unknown,
            reason: None,
        },
        UpdateState::Pending => State {
            status: Status::Pending,
            reason: None,
        },
        UpdateState::Committed => State {
            status: Status::Committed,
            reason: None,
        },
        UpdateState::RolledBack(reason) => State {
            status: Status::RolledBack,
            reason: Some(reason),
        },
    }
}

fn apply_result(
    result: Result<Result<(), AnyhowError>, JoinError>,
) -> Result<Response<Body>, ApiError> {
    match result {
        Ok(Ok(())) => Ok(api_http::json::no_content()),
        Ok(Err(error)) => Err(ApiError::internal(format!("{error:#}"))),
        Err(error) => Err(ApiError::internal(format!("Task panicked: {error}"))),
    }
}

fn already_current_event(version: &str) -> PrepareEvent {
    PrepareEvent::AlreadyCurrent {
        message: format!("System already at version {version}, nothing to do"),
    }
}

fn prepare_event(result: Result<String, AnyhowError>) -> PrepareEvent {
    match result {
        Ok(update_id) => PrepareEvent::Prepared { update_id },
        Err(error) => PrepareEvent::Failed {
            error: ApiError::internal(format!("{error:#}")),
        },
    }
}

fn check_against_installed(raw: &str, installed: &Config) -> Result<(), ApiError> {
    let Ok(candidate) = config::system::parse_from_str(raw) else {
        return Ok(());
    };

    candidate
        .validate_for_update(installed)
        .map_err(|error| ApiError::invalid_request(format!("Invalid config for update: {error}")))
}

#[cfg(test)]
mod tests {
    use api::error::Code;
    use config::system::API_VERSION;

    use super::*;

    #[test]
    fn update_status_maps_every_variant() {
        // ARRANGE / ACT
        let unknown = map_status(UpdateState::Unknown);
        let pending = map_status(UpdateState::Pending);
        let committed = map_status(UpdateState::Committed);
        let rolled_back = map_status(UpdateState::RolledBack("health failed".to_owned()));

        // ASSERT
        assert_eq!(
            unknown,
            State {
                status: Status::Unknown,
                reason: None,
            }
        );
        assert_eq!(
            pending,
            State {
                status: Status::Pending,
                reason: None,
            }
        );
        assert_eq!(
            committed,
            State {
                status: Status::Committed,
                reason: None,
            }
        );
        assert_eq!(
            rolled_back,
            State {
                status: Status::RolledBack,
                reason: Some("health failed".to_owned()),
            }
        );
    }

    #[test]
    fn apply_returned_is_no_content_and_error_is_internal() {
        // ARRANGE
        let returned: Result<Result<(), AnyhowError>, JoinError> = Ok(Ok(()));
        let failed: Result<Result<(), AnyhowError>, JoinError> =
            Ok(Err(anyhow::anyhow!("kexec failed")));

        // ACT
        let success = apply_result(returned).expect("returned update is accepted");
        let Err(error) = apply_result(failed) else {
            panic!("kexec failure must error");
        };

        // ASSERT
        assert_eq!(success.status().as_u16(), 204);
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("kexec failed"));
    }

    #[test]
    fn undecodable_documents_skip_the_installed_check() {
        // ARRANGE
        let installed = Config::default();
        let raw = "api_version = \"muak.dev/config/v9-future\"\n\n[host]\nname = \"muak\"\n";

        // ACT
        let result = check_against_installed(raw, &installed);

        // ASSERT
        result.expect("a future schema must be stored as is");
    }

    #[test]
    fn prepare_terminal_events_map_ok_and_error() {
        // ARRANGE / ACT
        let prepared = prepare_event(Ok("update-1".to_owned()));
        let failed = prepare_event(Err(anyhow::anyhow!("fetch failed")));
        let current = already_current_event("v2.0.0");

        // ASSERT
        assert_eq!(
            prepared,
            PrepareEvent::Prepared {
                update_id: "update-1".to_owned(),
            }
        );
        let PrepareEvent::Failed { error } = failed else {
            panic!("prepare error must be a failed event");
        };
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("fetch failed"));
        assert_eq!(
            current,
            PrepareEvent::AlreadyCurrent {
                message: "System already at version v2.0.0, nothing to do".to_owned(),
            }
        );
    }

    #[test]
    fn immutable_disk_changes_are_rejected() {
        // ARRANGE
        let installed = Config::default();
        let raw = format!(
            "api_version = \"{API_VERSION}\"\n\n[host]\nname = \"muak\"\nport = 50051\n\
             ntp = \"pool.ntp.org\"\n\n[release]\nversion = \"v2.0.0\"\n\n\
             [disk]\nwwid = \"eui.0025385b71a1c7d4\"\n"
        );

        // ACT
        let error = check_against_installed(&raw, &installed)
            .expect_err("a new system disk must be rejected");

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
    }
}
