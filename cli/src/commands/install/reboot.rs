//! Verification that the freshly installed system comes back online.

use core::time::Duration;
use std::time::Instant;

use anyhow::Result;
use api::provision::config::Document;
use api_http::client::provision;
use tui::live::steps::Steps;

use crate::client::connection::Connection;

const POLL_TIMEOUT: Duration = Duration::from_secs(10);
const WAIT_TIMEOUT: Duration = Duration::from_mins(5);
const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Polls the server after reboot to verify the install succeeded.
///
/// # Errors
///
/// Returns an error when the wait times out or output cannot be written.
pub async fn wait(connection: &mut Connection, steps: &Steps) -> Result<()> {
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

        if poll_config(connection).await {
            steps.complete("System is back online. Installation verified successfully!");

            return Ok(());
        }

        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Polls the config endpoint once and checks that it answers.
///
/// # Errors
///
/// Returns an error when the request cannot be built, times out, or fails.
pub async fn fetch_config(connection: &mut Connection) -> Result<Document> {
    let client = connection.connect().await?;

    provision::config(client, POLL_TIMEOUT)
        .await
        .map_err(Into::into)
}

async fn poll_config(connection: &mut Connection) -> bool {
    if fetch_config(connection).await.is_ok() {
        return true;
    }
    connection.disconnect();

    false
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    #[test]
    fn poll_timeout_is_ten_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(super::POLL_TIMEOUT, Duration::from_secs(10));
        assert_eq!(super::WAIT_TIMEOUT, Duration::from_mins(5));
    }
}
