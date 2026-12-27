//! Power management.

use core::time::Duration;

use anyhow::{Context as _, Result};
use api::route::Method;
use api_http::client::Client;
use tui::console::Console;

use crate::commands::consent;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Requests a reboot of the target system.
pub(crate) async fn reboot(client: &mut Client, console: &Console) -> Result<()> {
    let steps = console.steps()?;

    steps.start("Requesting reboot...");

    let request = api_http::client::empty_request(Method::Post, "/v1/power/reboot")?;

    match client.call_empty(request, REQUEST_TIMEOUT).await {
        Ok(()) => steps.complete("Reboot scheduled, the system will restart shortly"),
        Err(error) => {
            steps.fail("Reboot request failed");
            let _finish_result = steps.finish();

            return Err(error).context("Failed to send reboot request");
        }
    }

    steps.finish()?;

    Ok(())
}

/// Requests a shutdown of the target system.
pub(crate) async fn shutdown(client: &mut Client, console: &Console, yes: bool) -> Result<()> {
    consent::confirm("Shutdown the system?", yes)?;

    let steps = console.steps()?;

    steps.start("Requesting shutdown...");

    let request = api_http::client::empty_request(Method::Post, "/v1/power/shutdown")?;

    match client.call_empty(request, REQUEST_TIMEOUT).await {
        Ok(()) => steps.complete("Shutdown scheduled, the system will power off shortly"),
        Err(error) => {
            steps.fail("Shutdown request failed");
            let _finish_result = steps.finish();

            return Err(error).context("Failed to send shutdown request");
        }
    }

    steps.finish()?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

    fn power_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let expected = parts.method.as_str() == "POST"
            && matches!(parts.uri.path(), "/v1/power/reboot" | "/v1/power/shutdown");
        if !expected {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(Ok(api_http::json::no_content()))
    }

    #[test]
    fn power_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }

    #[tokio::test]
    async fn reboot_and_shutdown_expect_no_content() {
        // ARRANGE
        let server = MockHttpServer::start(power_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let reboot_result = reboot(&mut client, &console).await;
        let shutdown_result = shutdown(&mut client, &console, true).await;

        // ASSERT
        reboot_result.expect("reboot should succeed");
        shutdown_result.expect("shutdown should succeed");
        server.shutdown().await;
    }
}
