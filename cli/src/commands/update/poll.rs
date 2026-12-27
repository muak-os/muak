//! Update status polling after the apply trigger.

use core::time::Duration;
use std::time::Instant;

use anyhow::Result;
use api::provision::update::{State, Status};
use api::route::Method;
use tui::live::steps::Steps;

use crate::client::connection::Session;

const UNKNOWN_WARN_THRESHOLD: u32 = 30;
const POLL_TIMEOUT: Duration = Duration::from_secs(10);

/// Outcome of one update status poll.
pub enum Outcome {
    /// Update committed successfully.
    Done,
    /// Update rolled back with a reason.
    Failed(String),
    /// Update is still pending.
    Pending,
    /// Server does not recognize the update.
    Unknown,
    /// Poll could not reach the server.
    Unreachable(String),
}

struct PollFeedback {
    unreachable: u32,
    unknown: u32,
    unknown_warned: bool,
}

impl PollFeedback {
    fn on_pending(&mut self, steps: &Steps) {
        if self.unreachable > 0 {
            steps.start(format!(
                "Update pending (reachable again after {} failed poll(s))",
                self.unreachable
            ));
        }
        self.unreachable = 0;
        self.unknown = 0;
        self.unknown_warned = false;
    }

    fn on_unknown(&mut self, steps: &Steps, update_id: &str) {
        self.unreachable = 0;
        self.unknown = self.unknown.saturating_add(1);

        if self.unknown >= UNKNOWN_WARN_THRESHOLD && !self.unknown_warned {
            self.unknown_warned = true;
            steps.start(format!(
                "Server does not recognize update {update_id}; it may have rolled \
                 back without a journal entry. Check 'muakctl rollback history'."
            ));
        }
    }

    fn on_unreachable(&mut self, steps: &Steps, err: &str) {
        self.unreachable = self.unreachable.saturating_add(1);

        if self.unreachable == 1 || self.unreachable.is_multiple_of(5) {
            steps.start(format!(
                "Waiting for system ({} failed polls): {err}",
                self.unreachable
            ));
        }
    }
}

/// Waits for an update to finish with explicit deadline and poll interval.
///
/// # Errors
///
/// Returns an error when the update fails or the deadline expires.
pub async fn wait_for_completion_with(
    session: &Session,
    update_id: &str,
    steps: Steps,
    deadline: Duration,
    poll_interval: Duration,
) -> Result<()> {
    let start = Instant::now();
    let mut feedback = PollFeedback {
        unreachable: 0,
        unknown: 0,
        unknown_warned: false,
    };

    loop {
        if start.elapsed() > deadline {
            steps.fail("Timeout waiting for system to come back online after update");
            let _finish_result = steps.finish();

            return Err(anyhow::anyhow!(
                "Timed out waiting for update {update_id} to complete. The machine may \
                 still be booting, or may have rolled back - check `muakctl rollback \
                 history` and `muakctl config history`."
            ));
        }

        match status(session, update_id, &steps, POLL_TIMEOUT).await {
            Outcome::Done => {
                steps.finish()?;

                return Ok(());
            }
            Outcome::Failed(msg) => {
                steps.fail(&msg);
                let _finish_result = steps.finish();

                return Err(anyhow::anyhow!("{msg}"));
            }
            Outcome::Pending => feedback.on_pending(&steps),
            Outcome::Unknown => feedback.on_unknown(&steps, update_id),
            Outcome::Unreachable(err) => feedback.on_unreachable(&steps, &err),
        }

        tokio::time::sleep(poll_interval).await;
    }
}

/// Polls the update status once and classifies the result.
pub async fn status(
    session: &Session,
    update_id: &str,
    steps: &Steps,
    timeout_duration: Duration,
) -> Outcome {
    let path = format!("/v1/updates/{update_id}");
    let exchange = async {
        let mut client = session
            .connect()
            .await
            .map_err(|error| format!("connect failed: {error:#}"))?;
        let request = api_http::client::empty_request(Method::Get, &path)
            .map_err(|error| format!("status request failed: {error}"))?;

        client
            .call::<State>(request, timeout_duration)
            .await
            .map_err(|error| format!("status request failed: {error}"))
    };
    let state = match tokio::time::timeout(timeout_duration, exchange).await {
        Ok(Ok(state)) => state,
        Ok(Err(error)) => return Outcome::Unreachable(error),
        Err(_elapsed) => return Outcome::Unreachable("status poll timed out".to_owned()),
    };

    match state.status {
        Status::Committed => {
            let msg = format!("Update {update_id} committed successfully!");
            steps.complete(&msg);

            Outcome::Done
        }
        Status::RolledBack => {
            let reason = state.reason.unwrap_or_else(|| "Unknown error".to_owned());
            let msg = format!("Update {update_id} rolled back: {reason}");
            steps.fail(&msg);

            Outcome::Failed(msg)
        }
        Status::Pending => Outcome::Pending,
        Status::Unknown => Outcome::Unknown,
    }
}

/// Waits for an update to finish with the default deadline and poll interval.
pub(crate) async fn wait_for_completion(
    session: &Session,
    update_id: &str,
    steps: Steps,
) -> Result<()> {
    wait_for_completion_with(
        session,
        update_id,
        steps,
        Duration::from_mins(5),
        Duration::from_secs(2),
    )
    .await
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::POLL_TIMEOUT;

    #[test]
    fn poll_timeout_matches_contract() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(POLL_TIMEOUT, Duration::from_secs(10));
    }
}
