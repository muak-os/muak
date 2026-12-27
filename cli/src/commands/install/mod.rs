mod plan;
pub mod reboot;

use core::time::Duration;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use api::error::ApiError;
use api::provision::install::{Event, Plan, PlanRequest, Request as InstallRequest};
use api_http::client::provision;
use config::user::{ClientConfig, ServerContext};
use tui::console::Console;
use tui::live::steps::Steps;

use super::Failure;
use crate::client::connection::Connection;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

// Data received upon successful completion of the install process.
struct Completion {
    ca_pem: String,
    client_cert_pem: String,
    server_name: String,
}

/// Options selecting what the install command does.
pub struct Options {
    /// Whether to force installation despite soft preflight warnings.
    pub force: bool,
    /// Path to the install configuration file.
    pub config: PathBuf,
    /// Validate and print the plan without installing.
    pub dry_run: bool,
    /// Allow installing onto the disk that hosts the running system.
    pub allow_system_disk: bool,
}

/// Plans the install and runs it.
///
/// # Errors
///
/// Returns an error when the plan, stream, context save, or reboot wait fails.
pub async fn handle(
    connection: &mut Connection,
    options: Options,
    server_endpoint: &str,
    client_config: &mut ClientConfig,
    console: &Console,
) -> Result<()> {
    let config = read_config(&options.config)?;
    let plan = request_plan(connection, &config, &options).await?;

    plan::print(&plan, console)?;

    if options.dry_run {
        console.info("Dry run: nothing was written")?;

        return Ok(());
    }

    install(
        connection,
        &plan,
        config,
        &options,
        server_endpoint,
        client_config,
        console,
    )
    .await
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

async fn request_plan(
    connection: &mut Connection,
    config: &str,
    options: &Options,
) -> Result<Plan> {
    let body = PlanRequest {
        config: config.to_owned(),
        force: options.force,
        allow_system_disk: options.allow_system_disk,
    };
    let client = connection.connect().await?;

    provision::plan_install(client, &body, REQUEST_TIMEOUT)
        .await
        .map_err(plan::classify)
}

async fn install(
    connection: &mut Connection,
    plan: &Plan,
    config: String,
    options: &Options,
    server_endpoint: &str,
    client_config: &mut ClientConfig,
    console: &Console,
) -> Result<()> {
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
        tokio::time::timeout(REQUEST_TIMEOUT, consume_install(connection, &body, &steps)).await;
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

    steps.complete(format!("Successfully installed Muak to {target_disk}"));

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

    let mut reboot_connection = Connection::context(ctx);
    let reboot_result = reboot::wait(&mut reboot_connection, &steps).await;
    steps.finish()?;
    reboot_result?;

    console.success(&format!(
        "Context '{actual_name}' added and set as current."
    ))?;

    Ok(())
}

async fn consume_install(
    connection: &mut Connection,
    body: &InstallRequest,
    steps: &Steps,
) -> Result<Completion> {
    let response = {
        let client = connection.connect().await?;
        provision::install(client, body)
            .await
            .context("Failed to send install request")?
    };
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
    use api::provision::install::Request as InstallRequest;

    use super::*;

    #[test]
    fn install_timeout_is_ten_minutes() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(600));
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
