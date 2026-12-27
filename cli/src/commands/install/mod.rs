mod plan;
mod reboot;

use core::time::Duration;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Error as AnyhowError, Result};
use api::error::{ApiError, Code};
use api::provision::install::{Event, Plan, PlanRequest, Request as InstallRequest};
use api::route::Method;
use api_http::client::Client;
use config::user::{ClientConfig, ServerContext};
use tui::console::Console;
use tui::live::steps::Steps;

use super::Failure;
use crate::client::connection::Session;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

// Data received upon successful completion of the install process.
struct Completion {
    ca_pem: String,
    client_cert_pem: String,
    server_name: String,
}

/// Options selecting what the install command does.
pub(crate) struct Options {
    pub force: bool,
    pub config: PathBuf,
    pub dry_run: bool,
    pub allow_system_disk: bool,
}

/// Plans the install and runs it.
pub(crate) async fn handle(
    client: &mut Client,
    options: Options,
    server_endpoint: &str,
    console: &Console,
) -> Result<()> {
    let config = read_config(&options.config)?;
    let plan = request_plan(client, &config, &options).await?;

    plan::print(&plan, console)?;

    if options.dry_run {
        console.info("Dry run: nothing was written")?;

        return Ok(());
    }

    install(client, &plan, config, &options, server_endpoint, console).await
}

fn read_config(path: &Path) -> Result<String> {
    let raw = std::fs::read_to_string(path).map_err(|error| {
        Failure::usage(format!(
            "Failed to read config file '{}': {error}",
            path.display()
        ))
    })?;

    let parsed = config::system::parse_from_str(&raw).map_err(|error| {
        Failure::usage(format!("Invalid config file '{}': {error}", path.display()))
    })?;

    parsed.validate_for_install().map_err(|error| {
        Failure::usage(format!(
            "Invalid config for install in '{}': {error}",
            path.display()
        ))
    })?;

    Ok(raw)
}

async fn request_plan(client: &mut Client, config: &str, options: &Options) -> Result<Plan> {
    let body = PlanRequest {
        config: config.to_owned(),
        force: options.force,
        allow_system_disk: options.allow_system_disk,
    };
    let request = api_http::client::json_request(Method::Post, "/v1/install/plan", &body)?;

    client
        .call(request, REQUEST_TIMEOUT)
        .await
        .map_err(plan_error)
}

fn plan_error(error: ApiError) -> AnyhowError {
    match error.code() {
        Code::FailedPrecondition => {
            Failure::preflight(format!("Install preflight failed: {}", error.message())).into()
        }
        Code::InvalidRequest => Failure::usage(error.message().to_owned()).into(),
        Code::Unauthenticated
        | Code::PermissionDenied
        | Code::NotFound
        | Code::MethodNotAllowed
        | Code::AlreadyExists
        | Code::Conflict
        | Code::NotInstalled
        | Code::RequestTooLarge
        | Code::UnsupportedMediaType
        | Code::Unimplemented
        | Code::Unavailable
        | Code::Timeout
        | Code::Internal => AnyhowError::new(error),
    }
}

async fn install(
    client: &mut Client,
    plan: &Plan,
    config: String,
    options: &Options,
    server_endpoint: &str,
    console: &Console,
) -> Result<()> {
    let mut client_config = ClientConfig::load()?;
    let (key_pem, csr_pem) = pki::csr::generate("muak-admin", "Muak")?;

    let body = InstallRequest {
        force: options.force,
        config,
        csr: csr_pem,
        allow_system_disk: options.allow_system_disk,
    };

    let target_disk = plan::system_path(plan);
    let msg = format!("Installing Muak to {target_disk}...");
    console.info(&msg)?;

    let steps = console.steps()?;

    let result =
        tokio::time::timeout(REQUEST_TIMEOUT, consume_install(client, &body, &steps)).await;
    let result = match result {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => {
            let _finish_result = steps.finish();

            return Err(error);
        }
        Err(_elapsed) => {
            let _finish_result = steps.finish();

            return Err(ApiError::timeout("install stream timed out").into());
        }
    };

    let msg = format!("Successfully installed Muak to {target_disk}");
    steps.complete(&msg);

    let context_name = if result.server_name.is_empty() {
        "default"
    } else {
        &result.server_name
    };

    let ctx = ServerContext::from_pem(
        server_endpoint,
        &result.ca_pem,
        &result.client_cert_pem,
        key_pem.as_bytes(),
    );

    let actual_name = client_config.add_context(context_name, ctx.clone());
    client_config.set_current(&actual_name)?;
    client_config.save()?;

    let session = Session::Context(ctx);
    let reboot_result = reboot::wait(&session, &steps).await;
    steps.finish()?;
    reboot_result?;

    let msg = format!("Context '{actual_name}' added and set as current.");
    console.success(&msg)?;

    Ok(())
}

async fn consume_install(
    client: &mut Client,
    body: &InstallRequest,
    steps: &Steps,
) -> Result<Completion> {
    let request = api_http::client::json_request(Method::Post, "/v1/install", body)?;
    let response = client
        .send(request)
        .await
        .context("Failed to send install request")?;
    let mut lines = api_http::ndjson::expect(response).await?;
    let mut result: Option<Completion> = None;

    while let Some(event) = lines.next::<Event>().await? {
        match event {
            Event::Message { message } => steps.start(&message),
            Event::Failed { error } => {
                let msg = format!("Installation failed: {error}");
                steps.fail(&msg);

                return Err(Failure::incomplete(format!(
                    "{msg}. The installation may be incomplete."
                ))
                .into());
            }
            Event::Completed {
                ca_pem,
                client_cert_pem,
                server_name,
            } => {
                result = Some(Completion {
                    ca_pem,
                    client_cert_pem,
                    server_name,
                });
            }
        }
    }

    result.ok_or_else(|| {
        Failure::incomplete("Install stream ended without a completion or failure message").into()
    })
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::provision::install::{Plan, PlanRequest, PlannedPartition, Request as InstallRequest};
    use api_http::body::Body;
    use hyper::body::{Bytes, Incoming};
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tempfile::TempDir;
    use tokio::sync::mpsc;
    use tui::output::Flags;

    use super::*;

    fn failure_code(error: &AnyhowError) -> Option<i32> {
        error.downcast_ref::<Failure>().map(Failure::code)
    }

    #[test]
    fn plan_error_maps_preflight_usage_and_other_errors() {
        // ARRANGE
        let preflight = plan_error(ApiError::failed_precondition("Use --allow-system-disk"));
        let usage = plan_error(ApiError::invalid_request("bad config"));
        let other = plan_error(ApiError::internal("boom"));

        // ASSERT
        assert_eq!(failure_code(&preflight), Some(3_i32));
        assert!(preflight.to_string().contains("Install preflight failed"));
        assert_eq!(failure_code(&usage), Some(2_i32));
        assert!(other.downcast_ref::<ApiError>().is_some());
    }

    fn ndjson_events(events: &'static [u8]) -> Response<Body> {
        let (tx, rx) = mpsc::channel(1);
        let _task = tokio::spawn(async move {
            let _sent = tx.send(Bytes::from_static(events)).await;
        });

        api_http::ndjson::response(rx)
    }

    fn install_handler(
        events: &'static [u8],
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Clone {
        move |request: Request<Incoming>| {
            let (parts, _body) = request.into_parts();
            let key = (parts.method.as_str(), parts.uri.path());

            match key {
                ("POST", "/v1/install/plan") => core::future::ready(api_http::json::response(
                    StatusCode::OK,
                    &Plan {
                        system_disk: None,
                        wipe: false,
                        partitions: Vec::<PlannedPartition>::new(),
                    },
                )),
                ("POST", "/v1/install") => core::future::ready(Ok(ndjson_events(events))),
                (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
            }
        }
    }

    fn install_args(dir: &TempDir) -> Options {
        let path = dir.path().join("config.toml");
        let raw = format!(
            "{}\n[disk]\ndevice = \"/dev/sda\"\n",
            config::system::serialize_default().replace("version = \"\"", "version = \"v1.0.0\"")
        );
        std::fs::write(&path, raw).expect("write config");

        Options {
            force: false,
            config: path,
            dry_run: false,
            allow_system_disk: false,
        }
    }

    #[tokio::test]
    async fn install_failed_event_is_incomplete_exit_five() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let events =
            b"{\"type\":\"failed\",\"error\":{\"code\":\"internal\",\"message\":\"disk error\"}}\n";
        let server = MockHttpServer::start(install_handler(events)).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, install_args(&dir), "127.0.0.1:1", &console)
            .await
            .expect_err("failed install must exit incomplete");

        // ASSERT
        assert_eq!(failure_code(&error), Some(5_i32));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn install_stream_without_terminal_is_incomplete_exit_five() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let events = b"{\"type\":\"message\",\"message\":\"working\"}\n";
        let server = MockHttpServer::start(install_handler(events)).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, install_args(&dir), "127.0.0.1:1", &console)
            .await
            .expect_err("missing terminal must exit incomplete");

        // ASSERT
        assert_eq!(failure_code(&error), Some(5_i32));
        server.shutdown().await;
    }

    #[test]
    fn plan_requests_use_typed_types() {
        // ARRANGE
        let request = PlanRequest {
            config: "cfg".to_owned(),
            force: false,
            allow_system_disk: false,
        };
        let install_request = InstallRequest {
            force: false,
            config: "cfg".to_owned(),
            csr: "csr".to_owned(),
            allow_system_disk: false,
        };

        // ACT / ASSERT
        assert_eq!(request.config, install_request.config);
    }
}
