//! Post-boot gate: every supervised service must be ready or exit cleanly.

use core::future::Future;
use core::time::Duration;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use api::route::Method;
use api::service::{List, State, Status};
use api_http::client::Client;
use tokio::time::Instant;

const WINDOW: Duration = Duration::from_mins(4);
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const GRANOLA_SOCKET: &str = "/run/services/granola.sock";
const SERVICES_PATH: &str = "/v1/services";

/// Source of the supervised service states reported by granola.
pub(crate) trait States {
    /// Fetches the current state of every supervised service.
    fn list(&mut self) -> impl Future<Output = Result<Vec<State>>> + Send;
}

struct Granola {
    socket: PathBuf,
    client: Option<Client>,
}

impl Granola {
    fn new(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
            client: None,
        }
    }

    async fn connected(&mut self) -> Result<&mut Client> {
        if self.client.is_none() {
            let client = api_http::client::connect_unix(&self.socket, REQUEST_TIMEOUT)
                .await
                .context("Connect to granola")?;
            self.client = Some(client);
        }

        self.client.as_mut().context("Granola client is connected")
    }
}

impl States for Granola {
    async fn list(&mut self) -> Result<Vec<State>> {
        let request = api_http::client::empty_request(Method::Get, SERVICES_PATH)
            .context("Build service state request")?;
        let result = match self.connected().await {
            Ok(client) => client.call::<List>(request, REQUEST_TIMEOUT).await,
            Err(error) => return Err(error),
        };

        match result {
            Ok(List { states }) => Ok(states),
            Err(error) => {
                self.client = None;

                Err(error).context("List service states")
            }
        }
    }
}

/// Waits until granola reports every supervised service as ready or cleanly exited.
///
/// # Errors
///
/// Returns an error when granola is unreachable or the readiness window expires.
pub(crate) async fn await_all_ready() -> Result<()> {
    let mut states = Granola::new(GRANOLA_SOCKET);

    wait_until_ready(&mut states, WINDOW).await
}

/// Polls `states` every [`POLL_INTERVAL`] until the gate passes or `window` expires.
///
/// Each poll is bounded by the remaining window, so a stalled connect or request
/// cannot outlive `window`.
///
/// # Errors
///
/// Returns an error once `window` elapsed, carrying the last error and the last
/// observed non-ready services.
pub(crate) async fn wait_until_ready<S: States>(states: &mut S, window: Duration) -> Result<()> {
    let deadline = Instant::now()
        .checked_add(window)
        .context("Readiness deadline overflow")?;
    let mut last_error: Option<String> = None;
    let mut last_offenders: Option<String> = None;

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return window_expired(window, last_error, last_offenders);
        }

        let budget = POLL_INTERVAL.min(remaining);
        match tokio::time::timeout(budget, states.list()).await {
            Ok(Ok(observed)) => match assess(&observed) {
                Ok(()) => return Ok(()),
                Err(e) => last_offenders = Some(format!("{e:#}")),
            },
            Ok(Err(e)) => last_error = Some(format!("{e:#}")),
            Err(_) => last_error = Some(format!("Poll timed out after {budget:?}")),
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        tokio::time::sleep(POLL_INTERVAL.min(remaining)).await;
    }
}

/// Returns an error when any service is not ready, naming the offenders.
///
/// A service satisfies the gate when it reports `ready`, or when it exited
/// cleanly: granola records a zero exit code as `stopping` with no restarts, so
/// a oneshot-style service that completed has not failed to start. A service
/// that stopped after any restart still fails the gate.
pub(crate) fn assess(states: &[State]) -> Result<()> {
    if states.is_empty() {
        anyhow::bail!("no services reported");
    }

    let offenders = offenders(states);
    if offenders.is_empty() {
        return Ok(());
    }

    anyhow::bail!("{}", offenders.join(", "))
}

fn offenders(states: &[State]) -> Vec<String> {
    states
        .iter()
        .filter(|state| !satisfied(state))
        .map(describe)
        .collect()
}

fn satisfied(state: &State) -> bool {
    state.status == Status::Ready || (state.status == Status::Stopping && state.restarts == 0)
}

fn describe(state: &State) -> String {
    format!("{}={}", state.name, state.status)
}

fn window_expired(
    window: Duration,
    last_error: Option<String>,
    last_offenders: Option<String>,
) -> Result<()> {
    let mut reason = last_offenders.unwrap_or_else(|| "no services observed".to_owned());
    if let Some(error) = last_error {
        reason = format!("{reason}; last error: {error}");
    }

    anyhow::bail!("Services not ready within {window:?}: {reason}")
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::collections::VecDeque;
    use std::path::PathBuf;

    use api::error::ApiError;
    use api::service::List;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use tempfile::TempDir;
    use tokio::net::UnixListener;
    use tokio::task::JoinHandle;

    use super::*;

    // A window spanning one poll interval plus a wide margin, so a second poll
    // always happens before the deadline even under scheduling overshoot.
    const TWO_POLLS: Duration = POLL_INTERVAL.saturating_add(Duration::from_secs(1));

    struct Fake {
        polls: VecDeque<Result<Vec<State>>>,
    }

    impl Fake {
        fn new(polls: Vec<Result<Vec<State>>>) -> Self {
            Self {
                polls: polls.into(),
            }
        }
    }

    impl States for Fake {
        fn list(&mut self) -> impl Future<Output = Result<Vec<State>>> {
            let poll = match self.polls.pop_front() {
                Some(poll) => poll,
                None => Err(anyhow::anyhow!("Fake polls exhausted")),
            };

            core::future::ready(poll)
        }
    }

    struct Stalled;

    impl States for Stalled {
        fn list(&mut self) -> impl Future<Output = Result<Vec<State>>> + Send {
            core::future::pending()
        }
    }

    struct Unreachable;

    impl States for Unreachable {
        fn list(&mut self) -> impl Future<Output = Result<Vec<State>>> + Send {
            core::future::ready(Err(anyhow::anyhow!("granola unreachable")))
        }
    }

    struct MockServer {
        _dir: TempDir,
        path: PathBuf,
        task: JoinHandle<()>,
    }

    impl MockServer {
        fn start(response: Result<List, ApiError>) -> Self {
            let dir = TempDir::new().expect("temp dir");
            let path = dir.path().join("granola.sock");
            let listener = UnixListener::bind(&path).expect("bind mock granola socket");
            let task = tokio::spawn(serve_mock(listener, response));

            Self {
                _dir: dir,
                path,
                task,
            }
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    async fn serve_mock(listener: UnixListener, response: Result<List, ApiError>) {
        let handler = move |request: Request<Incoming>| {
            core::future::ready(render_checked(&request, response.clone()))
        };
        let _result = api_http::server::serve_unix(
            listener,
            handler,
            core::future::pending::<()>(),
            |_message| {},
        )
        .await;
    }

    fn render_checked(
        request: &Request<Incoming>,
        response: Result<List, ApiError>,
    ) -> Result<Response<Body>, ApiError> {
        let expected_request = request.method().as_str() == "GET"
            && request.uri().path() == SERVICES_PATH
            && matches!(request.uri().query(), None | Some(""));
        if !expected_request {
            return Err(ApiError::invalid_request(
                "unexpected readiness request method, path, or query",
            ));
        }

        render(response)
    }

    fn render(response: Result<List, ApiError>) -> Result<Response<Body>, ApiError> {
        match response {
            Ok(list) => api_http::json::response(StatusCode::OK, &list),
            Err(error) => Err(error),
        }
    }

    fn state(name: &str, status: Status) -> State {
        State {
            name: name.to_owned(),
            status,
            restarts: 0,
            pid: None,
            health: None,
            last_message: None,
        }
    }

    fn stopped(name: &str, restarts: u32) -> State {
        State {
            restarts,
            ..state(name, Status::Stopping)
        }
    }

    #[test]
    fn assess_accepts_all_ready_states() {
        // ARRANGE
        let states = [state("apid", Status::Ready), state("timed", Status::Ready)];

        // ACT
        let outcome = assess(&states);

        // ASSERT
        outcome.expect("all ready states must pass");
    }

    #[test]
    fn assess_accepts_clean_exits() {
        // ARRANGE
        let states = [state("apid", Status::Ready), stopped("consoled", 0)];

        // ACT
        let outcome = assess(&states);

        // ASSERT
        outcome.expect("a clean exit must satisfy the gate");
    }

    #[test]
    fn assess_rejects_stopping_after_a_restart() {
        // ARRANGE
        let states = [state("apid", Status::Ready), stopped("consoled", 1)];

        // ACT
        let error = assess(&states).expect_err("a restarted service must be rejected");

        // ASSERT
        assert_eq!(error.to_string(), "consoled=stopping");
    }

    #[test]
    fn assess_rejects_unhealthy_statuses() {
        // ARRANGE
        let statuses = [
            Status::Degraded,
            Status::Starting,
            Status::Pending,
            Status::Failed,
        ];

        for status in statuses {
            // ACT
            let outcome = assess(&[state("apid", status)]);

            // ASSERT
            let error = outcome.expect_err("non-ready status must be rejected");
            assert!(
                error.to_string().contains(&format!("apid={status}")),
                "error '{error}' must name 'apid={status}'"
            );
        }
    }

    #[test]
    fn assess_rejects_mixed_states_naming_offenders() {
        // ARRANGE
        let states = [
            state("apid", Status::Ready),
            state("timed", Status::Degraded),
            state("networkd", Status::Starting),
        ];

        // ACT
        let error = assess(&states).expect_err("mixed states must be rejected");

        // ASSERT
        assert_eq!(error.to_string(), "timed=degraded, networkd=starting");
    }

    #[test]
    fn assess_rejects_empty_states() {
        // ARRANGE
        let states: [State; 0] = [];

        // ACT
        let error = assess(&states).expect_err("empty states must be rejected");

        // ASSERT
        assert!(error.to_string().contains("no services reported"));
    }

    #[tokio::test(start_paused = true)]
    async fn wait_until_ready_succeeds_on_the_first_poll() {
        // ARRANGE
        let mut fake = Fake::new(vec![Ok(vec![state("apid", Status::Ready)])]);

        // ACT
        let outcome = wait_until_ready(&mut fake, Duration::from_millis(100)).await;

        // ASSERT
        outcome.expect("an all ready first poll must pass without waiting");
        assert!(fake.polls.is_empty(), "the single poll must be consumed");
    }

    #[tokio::test(start_paused = true)]
    async fn wait_until_ready_succeeds_on_a_later_poll() {
        // ARRANGE
        let mut fake = Fake::new(vec![
            Ok(vec![state("apid", Status::Starting)]),
            Ok(vec![state("apid", Status::Ready)]),
        ]);

        // ACT
        let outcome = wait_until_ready(&mut fake, TWO_POLLS).await;

        // ASSERT
        outcome.expect("a later poll is all ready");
        assert!(fake.polls.is_empty(), "both polls must be consumed");
    }

    #[tokio::test(start_paused = true)]
    async fn wait_until_ready_expires_naming_offenders_and_last_error() {
        // ARRANGE
        let mut fake = Fake::new(vec![
            Err(anyhow::anyhow!("granola unreachable")),
            Ok(vec![state("apid", Status::Degraded)]),
        ]);

        // ACT
        let error = wait_until_ready(&mut fake, TWO_POLLS)
            .await
            .expect_err("services never become ready");

        // ASSERT
        let message = error.to_string();
        assert!(
            message.contains("within"),
            "error '{message}' must mention the window"
        );
        assert!(
            message.contains("apid=degraded"),
            "error '{message}' must name the offender"
        );
        assert!(
            message.contains("last error") && message.contains("granola unreachable"),
            "error '{message}' must carry the last error"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn wait_until_ready_retries_connection_errors() {
        // ARRANGE
        let mut fake = Fake::new(vec![
            Err(anyhow::anyhow!("granola unreachable")),
            Ok(vec![state("apid", Status::Ready)]),
        ]);

        // ACT
        let outcome = wait_until_ready(&mut fake, TWO_POLLS).await;

        // ASSERT
        outcome.expect("connection errors must not be fatal");
        assert!(fake.polls.is_empty(), "every poll must be consumed");
    }

    #[tokio::test(start_paused = true)]
    async fn wait_until_ready_expires_when_a_poll_stalls() {
        // ARRANGE
        let mut stalled = Stalled;

        // ACT
        let outcome = tokio::time::timeout(
            Duration::from_secs(2),
            wait_until_ready(&mut stalled, Duration::from_millis(150)),
        )
        .await;

        // ASSERT
        let error = outcome
            .expect("the poll must be bounded by the window, not by the stalled call")
            .expect_err("a stalled poll must expire the window");
        let message = error.to_string();
        assert!(
            message.contains("no services observed"),
            "error '{message}' must report no observed services"
        );
        assert!(
            message.contains("last error") && message.contains("Poll timed out"),
            "error '{message}' must carry the poll timeout"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn wait_until_ready_expires_without_observing_services() {
        // ARRANGE
        let mut unreachable = Unreachable;

        // ACT
        let error = wait_until_ready(&mut unreachable, Duration::from_millis(150))
            .await
            .expect_err("services are never observed");

        // ASSERT
        let message = error.to_string();
        assert!(
            message.contains("no services observed"),
            "error '{message}' must report no observed services"
        );
        assert!(
            message.contains("last error") && message.contains("granola unreachable"),
            "error '{message}' must carry the last error"
        );
    }

    #[tokio::test]
    async fn readiness_client_lists_services_over_http2_unix_socket() {
        // ARRANGE
        let expected = vec![state("apid", Status::Ready), stopped("consoled", 0)];
        let server = MockServer::start(Ok(List {
            states: expected.clone(),
        }));
        let mut granola = Granola::new(server.path.clone());

        // ACT
        let listed = granola.list().await.expect("list service states");
        let outcome = wait_until_ready(&mut granola, Duration::from_millis(100)).await;

        // ASSERT
        assert_eq!(listed, expected);
        outcome.expect("ready and clean-exit states must satisfy readiness");
    }

    #[tokio::test]
    async fn readiness_client_propagates_backend_errors() {
        // ARRANGE
        let server = MockServer::start(Err(ApiError::unavailable("granola unavailable")));
        let mut granola = Granola::new(server.path.clone());

        // ACT
        let error = granola.list().await.expect_err("backend error must fail");

        // ASSERT
        let message = format!("{error:#}");
        assert!(
            message.contains("List service states"),
            "error '{message}' must include operation context"
        );
        assert!(
            message.contains("granola unavailable"),
            "error '{message}' must include backend error"
        );
    }
}
