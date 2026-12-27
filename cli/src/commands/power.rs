//! Power management.

use core::time::Duration;

use anyhow::{Context as _, Result};
use api::route::Method;
use api_http::client::Client;
use tui::console::Console;

use crate::commands::consent;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Requests a reboot of the target system.
///
/// # Errors
///
/// Returns an error when the request fails or output cannot be written.
pub async fn reboot(client: &mut Client, console: &Console) -> Result<()> {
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
///
/// # Errors
///
/// Returns an error when the request fails, consent is declined, or output cannot be written.
pub async fn shutdown(client: &mut Client, console: &Console, yes: bool) -> Result<()> {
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
    use core::time::Duration;

    use super::REQUEST_TIMEOUT;

    #[test]
    fn power_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }
}
