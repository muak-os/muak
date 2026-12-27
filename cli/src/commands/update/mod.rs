pub mod poll;
mod progress;
mod request;
pub mod trigger;

use core::time::Duration;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Error as AnyhowError, Result};
use api::error::ApiError;
use api::provision::config::Document;
use api::provision::update::PrepareEvent;
use api::route::Method;
use api_http::body::Body;
use api_http::client::Client;
use config::system::Config;
use hyper::Request;
use tui::console::Console;
use tui::live::steps::Steps;

use self::progress::Progress;
use self::trigger::Outcome;
use crate::client::connection::Session;

const UPDATE_TIMEOUT: Duration = Duration::from_secs(600);

enum PrepareOutcome {
    AlreadyCurrent(String),
    Prepared(String),
}

/// Handles the update command.
///
/// # Errors
///
/// Returns an error when connecting, preparing, triggering, or polling fails.
pub async fn handle(
    session: &Session,
    version: Option<String>,
    config_path: Option<PathBuf>,
    force: bool,
    offline: bool,
    console: &Console,
) -> Result<()> {
    ensure_target(version.as_deref(), config_path.as_deref())?;

    let mut client = tokio::time::timeout(UPDATE_TIMEOUT, session.connect())
        .await
        .map_err(|_elapsed| AnyhowError::new(ApiError::timeout("connection timed out")))??;
    let installed = fetch_installed_config(&mut client).await?;
    let payload = request::request_payload(version, config_path.as_deref(), &installed)?;
    if let Some(warning) = payload.warning.as_deref() {
        console.warn(warning)?;
    }

    let steps = console.steps()?;
    let reporter = Progress::new(&steps, console.stderr().verbose);

    let request = api_http::client::json_request(
        Method::Post,
        "/v1/updates/prepare",
        &request::prepare_request(&payload, force, offline)?,
    )?;

    let outcome_result = tokio::time::timeout(
        UPDATE_TIMEOUT,
        consume_prepare(&mut client, request, &steps, &reporter),
    )
    .await;
    let outcome = match outcome_result {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(error)) => {
            let _finish_result = steps.finish();

            return Err(error);
        }
        Err(_elapsed) => {
            let _finish_result = steps.finish();

            return Err(AnyhowError::new(ApiError::timeout(
                "update prepare timed out",
            )));
        }
    };

    let update_id = match outcome {
        PrepareOutcome::AlreadyCurrent(message) => {
            steps.finish()?;
            console.success(&message)?;

            return Ok(());
        }
        PrepareOutcome::Prepared(update_id) => update_id,
    };

    let prepared_msg = format!("Update prepared. ID: {update_id}");
    steps.complete(&prepared_msg);

    steps.start("Triggering update...");

    match trigger::trigger(session, &update_id, trigger::APPLY_TIMEOUT).await {
        Outcome::Success => {}
        Outcome::AssumeReboot(detail) => steps.start(trigger::reboot_notice(&detail)),
        Outcome::Failed(error) => {
            let msg = trigger::failure_message(&error);
            steps.fail(&msg);
            let _finish_result = steps.finish();

            return Err(AnyhowError::new(error));
        }
    }

    steps.start("Waiting for system to come back online...");

    poll::wait_for_completion(session, &update_id, steps).await?;

    console.success(&format!("Update {update_id} committed successfully!"))?;

    Ok(())
}

/// Requires the update target to be given as `--version`, `--config`, or both.
pub(crate) fn ensure_target(version: Option<&str>, config: Option<&Path>) -> Result<()> {
    match (version, config) {
        (None, None) => anyhow::bail!("one of --version or --config must be specified!"),
        _ => Ok(()),
    }
}

async fn consume_prepare(
    client: &mut Client,
    request: Request<Body>,
    steps: &Steps,
    reporter: &Progress,
) -> Result<PrepareOutcome> {
    let response = client
        .send(request)
        .await
        .context("Failed to send prepare_update request")?;
    let mut lines = api_http::ndjson::expect(response).await?;
    let mut outcome: Option<PrepareOutcome> = None;

    while let Some(event) = lines.next::<PrepareEvent>().await? {
        match event {
            PrepareEvent::Message { message } => steps.start(&message),
            PrepareEvent::AlreadyCurrent { message } => {
                outcome = Some(PrepareOutcome::AlreadyCurrent(message));
            }
            PrepareEvent::Prepared { update_id } => {
                outcome = Some(PrepareOutcome::Prepared(update_id));
            }
            PrepareEvent::Failed { error } => {
                let msg = format!("Update preparation failed: {error}");
                steps.fail(&msg);

                return Err(AnyhowError::new(error));
            }
            event @ (PrepareEvent::StageStarted { .. }
            | PrepareEvent::StageCompleted { .. }
            | PrepareEvent::Sized { .. }
            | PrepareEvent::Node { .. }
            | PrepareEvent::Note { .. }
            | PrepareEvent::ArtifactBytes { .. }) => reporter.report(event),
        }
    }

    outcome.ok_or_else(|| {
        steps.fail("Prepare update stream ended without completion");

        anyhow::anyhow!("Prepare update stream ended without completion")
    })
}

async fn fetch_installed_config(client: &mut Client) -> Result<Config> {
    let request = api_http::client::empty_request(Method::Get, "/v1/config")?;
    let Document { config } = client
        .call(request, UPDATE_TIMEOUT)
        .await
        .context("Failed to fetch installed config from server")?;

    config::system::parse_from_str(&config).context("Failed to parse installed config from server")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn target_requires_version_or_config() {
        // ARRANGE
        let config = Path::new("config.toml");

        // ACT
        let neither = ensure_target(None, None);
        let version_only = ensure_target(Some("v1.2.0"), None);
        let config_only = ensure_target(None, Some(config));

        // ASSERT
        neither.expect_err("a missing target must be rejected");
        version_only.expect("a version target is valid");
        config_only.expect("a config target is valid");
    }

    #[test]
    fn target_accepts_version_and_config_together() {
        // ARRANGE
        let config = Path::new("config.toml");

        // ACT
        let both = ensure_target(Some("v1.2.0"), Some(config));

        // ASSERT
        both.expect("a version may accompany a config");
    }

    #[test]
    fn update_timeouts_match_contract() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(UPDATE_TIMEOUT, Duration::from_secs(600));
        assert_eq!(trigger::APPLY_TIMEOUT, Duration::from_secs(10));
    }
}
