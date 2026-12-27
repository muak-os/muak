//! Integration tests for update status polling.

pub mod common;

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::sync::Arc;
    use core::future::{Pending, Ready};
    use core::sync::atomic::{AtomicUsize, Ordering};
    use core::time::Duration;

    use api::error::ApiError;
    use api::provision::update::{State, Status};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::update::poll::{
        Outcome, status as poll_status, wait_for_completion_with,
    };
    use tui::glyphs::Glyphs;
    use tui::live::steps::Steps;
    use tui::output::{Mode, Output};
    use tui::screen::ansi::Ansi;
    use tui::size::Size;
    use tui::style::Theme;

    use crate::common::http::MockHttpServer;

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

    async fn outcome_for(status: Status, reason: Option<&'static str>) -> Outcome {
        let steps = quiet_steps();
        let server = MockHttpServer::start(state_handler(status, reason));
        let mut connection = server.connect().await;
        let outcome =
            poll_status(&mut connection, "update-1", &steps, Duration::from_secs(1)).await;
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
        assert!(matches!(committed, Outcome::Done));
        assert!(matches!(
            rolled_back,
            Outcome::Failed(ref message) if message.contains("health failed")
        ));
        assert!(matches!(pending, Outcome::Pending));
        assert!(matches!(unknown, Outcome::Unknown));
    }

    #[tokio::test]
    async fn poll_status_timeout_is_unreachable() {
        // ARRANGE
        let steps = quiet_steps();
        let server = MockHttpServer::start(stalled_handler);
        let mut connection = server.connect().await;

        // ACT
        let outcome = poll_status(
            &mut connection,
            "update-1",
            &steps,
            Duration::from_millis(50),
        )
        .await;

        // ASSERT
        assert!(matches!(
            outcome,
            Outcome::Unreachable(ref message) if message.contains("timed out")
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
        let server = MockHttpServer::start(sequence_handler(states));
        let mut connection = server.connect().await;
        let steps = quiet_steps();

        // ACT
        let result = wait_for_completion_with(
            &mut connection,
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
        let server = MockHttpServer::start(state_handler(Status::RolledBack, Some("boot failed")));
        let mut connection = server.connect().await;
        let steps = quiet_steps();

        // ACT
        let error = wait_for_completion_with(
            &mut connection,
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
        let server = MockHttpServer::start(state_handler(Status::Unknown, None));
        let mut connection = server.connect().await;
        let steps = quiet_steps();

        // ACT
        let error = wait_for_completion_with(
            &mut connection,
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
