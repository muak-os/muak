//! `service` command implementation over the HTTP/2 JSON API.

use core::time::Duration;

use anyhow::Result;
use api::route::Method;
use api::service::{List, State};
use api_http::client::Client;
use clap::Subcommand;
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const COLUMNS: [&str; 6] = ["SERVICE", "STATE", "HEALTH", "PID", "RESTARTS", "MESSAGE"];
const ABSENT: &str = "-";

/// Service subcommands.
#[derive(Subcommand)]
pub enum Action {
    /// Lists every supervised service.
    List,
    /// Shows the state of a single supervised service.
    Status {
        /// Name of the supervised service.
        name: String,
    },
}

/// Handles the service command group.
pub(crate) async fn handle(client: &mut Client, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::List => list(client, console).await,
        Action::Status { name } => status(client, &name, console).await,
    }
}

/// Resolves the command line into an action, defaulting to the list view.
pub(crate) fn action(action: Option<Action>, name: Option<String>) -> Action {
    action.unwrap_or_else(|| name.map_or(Action::List, |name| Action::Status { name }))
}

async fn list(client: &mut Client, console: &Console) -> Result<()> {
    let states = fetch(client).await?;

    print(&states, console)
}

async fn status(client: &mut Client, name: &str, console: &Console) -> Result<()> {
    let states = fetch(client).await?;

    let state = select(&states, name)?;

    print(core::slice::from_ref(state), console)
}

fn select<'a>(states: &'a [State], name: &str) -> Result<&'a State> {
    states
        .iter()
        .find(|state| state.name == name)
        .ok_or_else(|| anyhow::anyhow!("Service '{name}' not found. Run 'muakctl service list'."))
}

async fn fetch(client: &mut Client) -> Result<Vec<State>> {
    fetch_with_timeout(client, REQUEST_TIMEOUT).await
}

async fn fetch_with_timeout(client: &mut Client, timeout: Duration) -> Result<Vec<State>> {
    let request = api_http::client::empty_request(Method::Get, "/v1/services")?;

    let List { states } = client.call(request, timeout).await?;

    Ok(states)
}

fn print(states: &[State], console: &Console) -> Result<()> {
    if states.is_empty() {
        console.line(Role::Warn, "No services reported")?;

        return Ok(());
    }

    let mut table = Table::new().header(&COLUMNS);

    for row in rows(states) {
        table = table.row(&row);
    }

    console.table(&table)?;

    Ok(())
}

fn rows(states: &[State]) -> Vec<[String; 6]> {
    states.iter().map(row).collect()
}

fn row(state: &State) -> [String; 6] {
    [
        state.name.clone(),
        state.status.to_string(),
        state
            .health
            .as_ref()
            .map_or_else(|| ABSENT.to_owned(), |health| health.as_str().to_owned()),
        state
            .pid
            .map_or_else(|| ABSENT.to_owned(), |pid| pid.to_string()),
        state.restarts.to_string(),
        state
            .last_message
            .as_deref()
            .map_or_else(|| ABSENT.to_owned(), str::to_owned),
    ]
}

#[cfg(test)]
mod tests {
    use core::future::{Pending, Ready};
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::service::{Health, Status};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

    fn list_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let uri = parts.uri;
        if uri.path() != "/v1/services" || uri.query().is_some() {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request URI")));
        }
        let states = vec![state("alpha", Status::Ready, 0), unreported("beta")];

        core::future::ready(api_http::json::response(StatusCode::OK, &List { states }))
    }

    fn stalled_handler(_request: Request<Incoming>) -> Pending<Result<Response<Body>, ApiError>> {
        core::future::pending()
    }

    fn state(name: &str, status: Status, restarts: u32) -> State {
        State {
            name: name.to_owned(),
            status,
            restarts,
            pid: Some(42_i32),
            health: Some(Health::Healthy),
            last_message: None,
        }
    }

    fn reported(name: &str, message: &str) -> State {
        State {
            last_message: Some(message.to_owned()),
            ..state(name, Status::Ready, 0)
        }
    }

    fn unreported(name: &str) -> State {
        State {
            pid: None,
            health: None,
            ..state(name, Status::Pending, 0)
        }
    }

    #[test]
    fn production_request_timeout_is_thirty_seconds() {
        // ARRANGE & ACT
        let request = REQUEST_TIMEOUT;

        // ASSERT
        assert_eq!(request, Duration::from_secs(30));
    }

    #[test]
    fn columns_pin_the_reported_order() {
        // ARRANGE
        let expected = ["SERVICE", "STATE", "HEALTH", "PID", "RESTARTS", "MESSAGE"];

        // ACT
        let columns = COLUMNS;

        // ASSERT
        assert_eq!(columns, expected);
    }

    #[test]
    fn rows_map_every_state_in_the_reported_order() {
        // ARRANGE
        let states = [
            state("alpha", Status::Ready, 0),
            unreported("beta"),
            State {
                pid: Some(7_i32),
                health: Some(Health::Degraded),
                last_message: Some("syncing".to_owned()),
                ..state("gamma", Status::Starting, 1)
            },
        ];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(
            rows,
            vec![
                ["alpha", "ready", "healthy", "42", "0", "-"].map(String::from),
                ["beta", "pending", "-", "-", "0", "-"].map(String::from),
                ["gamma", "starting", "degraded", "7", "1", "syncing"].map(String::from),
            ]
        );
    }

    #[test]
    fn rows_place_a_dash_for_an_absent_pid() {
        // ARRANGE
        let states = [unreported("alpha")];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(rows[0][3], "-");
    }

    #[test]
    fn rows_place_a_dash_for_an_absent_health() {
        // ARRANGE
        let states = [unreported("alpha")];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(rows[0][2], "-");
    }

    #[test]
    fn rows_place_a_dash_for_an_absent_message() {
        // ARRANGE
        let states = [unreported("alpha")];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(rows[0][5], "-");
    }

    #[test]
    fn rows_render_the_raw_message_when_present() {
        // ARRANGE
        let states = [reported("alpha", "ready to serve")];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(rows[0][5], "ready to serve");
    }

    #[test]
    fn rows_keep_a_present_empty_message_distinct_from_an_absent_field() {
        // ARRANGE
        let states = [
            State {
                last_message: Some(String::new()),
                ..state("alpha", Status::Ready, 0)
            },
            unreported("beta"),
        ];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(rows[0][5], "");
        assert_eq!(rows[1][5], "-");
    }

    #[test]
    fn action_defaults_to_list_and_resolves_a_bare_name_to_status() {
        // ARRANGE
        let cases = [
            (None, None),
            (Some(Action::List), None),
            (None, Some("alpha".to_owned())),
        ];

        // ACT
        let resolved = cases.map(|(chosen, name)| action(chosen, name));

        // ASSERT
        assert!(matches!(resolved[0], Action::List));
        assert!(matches!(resolved[1], Action::List));
        assert!(matches!(&resolved[2], Action::Status { name } if name == "alpha"));
    }

    #[test]
    fn select_finds_the_exact_service_name() {
        // ARRANGE
        let states = [
            state("alpha", Status::Ready, 0),
            state("beta", Status::Degraded, 3),
            state("gamma", Status::Starting, 1),
        ];

        // ACT
        let found = select(&states, "beta");
        let superstring = select(&states, "alphaa");

        // ASSERT
        let found = found.expect("beta should be selected");
        assert_eq!(found.name, "beta");
        assert_eq!(found.status, Status::Degraded);
        assert!(superstring.unwrap_err().to_string().contains("alphaa"));
    }

    #[test]
    fn select_rejects_an_unknown_name() {
        // ARRANGE
        let states = [state("alpha", Status::Ready, 0)];

        // ACT
        let unknown = select(&states, "delta");
        let empty = select(&[], "alpha");

        // ASSERT
        let message = unknown.expect_err("delta is not reported").to_string();
        assert!(message.contains("delta"));
        assert!(message.contains("muakctl service list"));
        assert!(empty.unwrap_err().to_string().contains("alpha"));
    }

    #[test]
    fn rows_are_empty_for_an_empty_snapshot() {
        // ARRANGE
        let states: [State; 0] = [];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(rows, Vec::<[String; 6]>::new());
    }

    #[tokio::test]
    async fn http_service_list_uses_typed_states() {
        // ARRANGE
        let server = MockHttpServer::start(list_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let list_result = handle(&mut client, Action::List, &console).await;
        let status_result = handle(
            &mut client,
            Action::Status {
                name: "alpha".to_owned(),
            },
            &console,
        )
        .await;
        let missing_result = handle(
            &mut client,
            Action::Status {
                name: "missing".to_owned(),
            },
            &console,
        )
        .await;

        // ASSERT
        list_result.expect("service list should succeed");
        status_result.expect("service status should succeed");
        assert!(
            missing_result
                .expect_err("missing service must fail")
                .to_string()
                .contains("missing")
        );
        server.shutdown().await;
    }

    #[tokio::test]
    async fn service_timeout_maps_to_api_timeout() {
        // ARRANGE
        let server = MockHttpServer::start(stalled_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");

        // ACT
        let error = fetch_with_timeout(&mut client, Duration::from_millis(20))
            .await
            .expect_err("stalled service call must time out");
        drop(server);

        // ASSERT
        let api_error = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("API error in chain");
        assert_eq!(api_error.code(), Code::Timeout);
    }
}
