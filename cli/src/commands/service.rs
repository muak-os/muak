//! `service` command implementation over the HTTP/2 JSON API.

use core::time::Duration;

use anyhow::Result;
use api::service::{List, State};
use api_http::client::system;
use clap::Subcommand;
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

use crate::client::connection::Connection;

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
///
/// # Errors
///
/// Returns an error when the request fails or output cannot be written.
pub async fn handle(connection: &mut Connection, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::List => list(connection, console).await,
        Action::Status { name } => status(connection, &name, console).await,
    }
}

/// Resolves the command line into an action, defaulting to the list view.
pub(crate) fn action(action: Option<Action>, name: Option<String>) -> Action {
    action.unwrap_or_else(|| name.map_or(Action::List, |name| Action::Status { name }))
}

/// Fetches the service snapshot with an explicit timeout.
///
/// # Errors
///
/// Returns an error when the request fails or the timeout expires.
pub async fn fetch_with_timeout(
    connection: &mut Connection,
    timeout: Duration,
) -> Result<Vec<State>> {
    let client = connection.connect().await?;
    let List { states } = system::services(client, timeout).await?;

    Ok(states)
}

async fn list(connection: &mut Connection, console: &Console) -> Result<()> {
    let states = fetch(connection).await?;

    print(&states, console)
}

async fn status(connection: &mut Connection, name: &str, console: &Console) -> Result<()> {
    let states = fetch(connection).await?;

    let state = select(&states, name)?;

    print(core::slice::from_ref(state), console)
}

fn select<'a>(states: &'a [State], name: &str) -> Result<&'a State> {
    states
        .iter()
        .find(|state| state.name == name)
        .ok_or_else(|| anyhow::anyhow!("Service '{name}' not found. Run 'muakctl service list'."))
}

async fn fetch(connection: &mut Connection) -> Result<Vec<State>> {
    fetch_with_timeout(connection, REQUEST_TIMEOUT).await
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
    use core::time::Duration;

    use api::service::{Health, Status};

    use super::*;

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
}
