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

enum PollOutcome {
    Done,
    Failed(String),
    Pending,
    Unknown,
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

pub(super) async fn wait_for_completion(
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

async fn wait_for_completion_with(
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

        match poll_status(session, update_id, &steps, POLL_TIMEOUT).await {
            PollOutcome::Done => {
                steps.finish()?;

                return Ok(());
            }
            PollOutcome::Failed(msg) => {
                steps.fail(&msg);
                let _finish_result = steps.finish();

                return Err(anyhow::anyhow!("{msg}"));
            }
            PollOutcome::Pending => feedback.on_pending(&steps),
            PollOutcome::Unknown => feedback.on_unknown(&steps, update_id),
            PollOutcome::Unreachable(err) => feedback.on_unreachable(&steps, &err),
        }

        tokio::time::sleep(poll_interval).await;
    }
}

async fn poll_status(
    session: &Session,
    update_id: &str,
    steps: &Steps,
    timeout_duration: Duration,
) -> PollOutcome {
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
        Ok(Err(error)) => return PollOutcome::Unreachable(error),
        Err(_elapsed) => return PollOutcome::Unreachable("status poll timed out".to_owned()),
    };

    match state.status {
        Status::Committed => {
            let msg = format!("Update {update_id} committed successfully!");
            steps.complete(&msg);

            PollOutcome::Done
        }
        Status::RolledBack => {
            let reason = state.reason.unwrap_or_else(|| "Unknown error".to_owned());
            let msg = format!("Update {update_id} rolled back: {reason}");
            steps.fail(&msg);

            PollOutcome::Failed(msg)
        }
        Status::Pending => PollOutcome::Pending,
        Status::Unknown => PollOutcome::Unknown,
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::sync::Arc;
    use core::future::{Pending, Ready};
    use core::sync::atomic::{AtomicUsize, Ordering};

    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::glyphs::Glyphs;
    use tui::output::{Mode, Output};
    use tui::screen::ansi::Ansi;
    use tui::size::Size;
    use tui::style::Theme;

    use super::*;

    fn quiet_steps() -> Steps {
        Steps::new(
            Ansi::new(Vec::new(), Size::default()),
            Output {
                mode: Mode::Quiet,
                theme: Theme::plain(),
                glyphs: Glyphs::plain(),
                size: Size::default(),
                verbose: false,
            },
        )
        .expect("steps")
    }

    fn state_response(status: Status, reason: Option<&str>) -> Response<Body> {
        api_http::json::response(
            StatusCode::OK,
            &State {
                status,
                reason: reason.map(str::to_owned),
            },
        )
        .expect("state response")
    }

    fn state_reply(
        request: Request<Incoming>,
        status: Status,
        reason: Option<&str>,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/updates/update-1") => {
                core::future::ready(Ok(state_response(status, reason)))
            }
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    fn state_handler(
        status: Status,
        reason: Option<&'static str>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Clone {
        move |request: Request<Incoming>| state_reply(request, status, reason)
    }

    fn sequence_response(states: &[State], calls: &AtomicUsize) -> Response<Body> {
        let index = calls.load(Ordering::SeqCst);
        let _previous = calls.fetch_add(1, Ordering::SeqCst);
        let state = states
            .get(index)
            .or_else(|| states.first())
            .expect("at least one state");

        api_http::json::response(StatusCode::OK, state).expect("state response")
    }

    fn sequence_reply(
        request: Request<Incoming>,
        states: &[State],
        calls: &AtomicUsize,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/updates/update-1") => {
                core::future::ready(Ok(sequence_response(states, calls)))
            }
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    fn sequence_handler(
        states: Vec<State>,
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Clone {
        let states = Arc::new(states);
        let calls = Arc::new(AtomicUsize::new(0));

        move |request: Request<Incoming>| sequence_reply(request, &states, &calls)
    }

    fn stalled_handler(_request: Request<Incoming>) -> Pending<Result<Response<Body>, ApiError>> {
        core::future::pending()
    }

    #[test]
    fn poll_timeout_matches_contract() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(POLL_TIMEOUT, Duration::from_secs(10));
    }

    async fn outcome_for(status: Status, reason: Option<&'static str>) -> PollOutcome {
        let steps = quiet_steps();
        let server =
            MockHttpServer::start(state_handler(status, reason)).expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));
        let outcome = poll_status(&session, "update-1", &steps, Duration::from_secs(1)).await;
        let _finished = steps.finish();
        server.shutdown().await;

        outcome
    }

    #[tokio::test]
    async fn poll_status_maps_every_update_state() {
        // ARRANGE / ACT
        let committed = outcome_for(Status::Committed, None).await;
        let rolled_back = outcome_for(Status::RolledBack, Some("health failed")).await;
        let pending = outcome_for(Status::Pending, None).await;
        let unknown = outcome_for(Status::Unknown, None).await;

        // ASSERT
        assert!(matches!(committed, PollOutcome::Done));
        assert!(matches!(
            rolled_back,
            PollOutcome::Failed(ref message) if message.contains("health failed")
        ));
        assert!(matches!(pending, PollOutcome::Pending));
        assert!(matches!(unknown, PollOutcome::Unknown));
    }

    #[tokio::test]
    async fn poll_status_timeout_is_unreachable() {
        // ARRANGE
        let steps = quiet_steps();
        let server = MockHttpServer::start(stalled_handler).expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));

        // ACT
        let outcome = poll_status(&session, "update-1", &steps, Duration::from_millis(50)).await;

        // ASSERT
        assert!(matches!(
            outcome,
            PollOutcome::Unreachable(ref message) if message.contains("timed out")
        ));
        let _finished = steps.finish();
        server.shutdown().await;
    }

    #[tokio::test]
    async fn wait_for_completion_succeeds_after_pending() {
        // ARRANGE
        let states = vec![
            State {
                status: Status::Pending,
                reason: None,
            },
            State {
                status: Status::Committed,
                reason: None,
            },
        ];
        let server = MockHttpServer::start(sequence_handler(states)).expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));
        let steps = quiet_steps();

        // ACT
        let result = wait_for_completion_with(
            &session,
            "update-1",
            steps,
            Duration::from_secs(1),
            Duration::from_millis(5),
        )
        .await;

        // ASSERT
        result.expect("pending then committed must succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn wait_for_completion_fails_on_rollback() {
        // ARRANGE
        let server = MockHttpServer::start(state_handler(Status::RolledBack, Some("boot failed")))
            .expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));
        let steps = quiet_steps();

        // ACT
        let error = wait_for_completion_with(
            &session,
            "update-1",
            steps,
            Duration::from_secs(1),
            Duration::from_millis(5),
        )
        .await
        .expect_err("rollback must fail");

        // ASSERT
        assert!(error.to_string().contains("boot failed"));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn wait_for_completion_times_out_while_unknown() {
        // ARRANGE
        let server =
            MockHttpServer::start(state_handler(Status::Unknown, None)).expect("start mock server");
        let session = Session::Client(server.connect().await.expect("connect mock server"));
        let steps = quiet_steps();

        // ACT
        let error = wait_for_completion_with(
            &session,
            "update-1",
            steps,
            Duration::from_millis(40),
            Duration::from_millis(5),
        )
        .await
        .expect_err("unknown state must eventually time out");

        // ASSERT
        assert!(
            error
                .to_string()
                .contains("Timed out waiting for update update-1")
        );
        server.shutdown().await;
    }
}
