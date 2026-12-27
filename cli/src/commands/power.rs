//! Power management.

use core::time::Duration;

use anyhow::{Context as _, Result};
use api_http::client::provision;
use tui::console::Console;

use crate::client::connection::Connection;
use crate::commands::consent;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Requests a reboot of the target system.
///
/// # Errors
///
/// Returns an error when the request fails or output cannot be written.
pub async fn reboot(connection: &mut Connection, console: &Console) -> Result<()> {
    let steps = console.steps()?;

    steps.start("Requesting reboot...");

    let client = connection.connect().await?;
    match provision::reboot(client, REQUEST_TIMEOUT).await {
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
pub async fn shutdown(connection: &mut Connection, console: &Console, yes: bool) -> Result<()> {
    consent::confirm("Shutdown the system?", yes)?;

    let steps = console.steps()?;

    steps.start("Requesting shutdown...");

    let client = connection.connect().await?;
    match provision::shutdown(client, REQUEST_TIMEOUT).await {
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
