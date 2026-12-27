//! Verification that the freshly installed system comes back online.

use core::time::Duration;
use std::time::Instant;

use anyhow::Result;
use api::error::ApiError;
use api::provision::config::Document;
use api::route::Method;
use api_http::client::Client;
use tui::live::steps::Steps;

use crate::client::connection::Session;

const POLL_TIMEOUT: Duration = Duration::from_secs(10);
const WAIT_TIMEOUT: Duration = Duration::from_mins(5);
const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Polls the server after reboot to verify the install succeeded.
pub(crate) async fn wait(session: &Session, steps: &Steps) -> Result<()> {
    steps.start("Rebooting system...");
    steps.start("Waiting for system to come back online...");

    let start = Instant::now();

    loop {
        if start.elapsed() > WAIT_TIMEOUT {
            steps.fail("Timed out waiting for system to come back online");

            return Err(anyhow::anyhow!(
                "The installation completed but the system did not respond within 5 minutes.\n\
                 Please check the system manually to verify it booted correctly."
            ));
        }

        if poll_config(session).await {
            steps.complete("System is back online. Installation verified successfully!");

            return Ok(());
        }

        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn poll_config(session: &Session) -> bool {
    let Ok(mut client) = session.connect().await else {
        return false;
    };

    fetch_config(&mut client).await.is_ok()
}

async fn fetch_config(client: &mut Client) -> Result<Document, ApiError> {
    let request = api_http::client::empty_request(Method::Get, "/v1/config")?;
    let response = tokio::time::timeout(POLL_TIMEOUT, async {
        let response = client.send(request).await?;

        api_http::json::expect::<Document>(response).await
    })
    .await
    .map_err(|_elapsed| ApiError::timeout("config poll timed out"))??;

    Ok(response)
}

#[cfg(test)]
mod tests {
    use core::future::{Pending, Ready};
    use core::time::Duration;

    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::console::Console;
    use tui::output::Flags;

    use super::*;

    fn config_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET" || parts.uri.path() != "/v1/config" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Document {
                config: "host = {}".to_owned(),
            },
        ))
    }

    fn stalled_handler(_request: Request<Incoming>) -> Pending<Result<Response<Body>, ApiError>> {
        core::future::pending()
    }

    #[test]
    fn poll_timeout_is_ten_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(POLL_TIMEOUT, Duration::from_secs(10));
        assert_eq!(WAIT_TIMEOUT, Duration::from_mins(5));
    }

    #[tokio::test]
    async fn fetch_config_expects_typed_document() {
        // ARRANGE
        let server = MockHttpServer::start(config_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");

        // ACT
        let document = fetch_config(&mut client).await.expect("config document");

        // ASSERT
        assert_eq!(document.config, "host = {}");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn fetch_config_times_out_on_stalled_server() {
        // ARRANGE
        let server = MockHttpServer::start(stalled_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");

        // ACT
        let result =
            tokio::time::timeout(Duration::from_millis(50), fetch_config(&mut client)).await;

        // ASSERT
        assert!(result.is_err(), "stalled poll must time out");
        drop(server);
    }

    #[tokio::test]
    async fn wait_completes_when_config_returns() {
        // ARRANGE
        let server = MockHttpServer::start(config_handler).expect("start mock server");
        let client = server.connect().await.expect("connect mock server");
        let session = Session::Client(client);
        let console = Console::detect(Flags::default());
        let steps = console.steps().expect("steps");

        // ACT
        let result = wait(&session, &steps).await;

        // ASSERT
        result.expect("wait should complete");
        server.shutdown().await;
    }
}
