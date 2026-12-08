use anyhow::Result;
use clap::Subcommand;
use tonic::transport::Channel;
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

use crate::client::service_service::service_state_service_client::ServiceStateServiceClient;
use crate::client::service_service::{ListServiceStatesRequest, ServiceState};

const COLUMNS: [&str; 3] = ["SERVICE", "STATE", "RESTARTS"];

/// Service subcommands.
#[derive(Subcommand, Clone)]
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
pub(crate) async fn handle(
    client: &mut ServiceStateServiceClient<Channel>,
    action: Action,
    console: &Console,
) -> Result<()> {
    match action {
        Action::List => list(client, console).await,
        Action::Status { name } => status(client, &name, console).await,
    }
}

/// Resolves the command line into an action, defaulting to the list view.
pub(crate) fn action(action: Option<Action>, name: Option<String>) -> Action {
    action.unwrap_or_else(|| name.map_or(Action::List, |name| Action::Status { name }))
}

async fn list(client: &mut ServiceStateServiceClient<Channel>, console: &Console) -> Result<()> {
    let states = fetch(client).await?;

    print(&states, console)
}

async fn status(
    client: &mut ServiceStateServiceClient<Channel>,
    name: &str,
    console: &Console,
) -> Result<()> {
    let states = fetch(client).await?;

    let state = select(&states, name)?;

    print(core::slice::from_ref(state), console)
}

fn select<'a>(states: &'a [ServiceState], name: &str) -> Result<&'a ServiceState> {
    states
        .iter()
        .find(|state| state.name == name)
        .ok_or_else(|| anyhow::anyhow!("Service '{name}' not found. Run 'muakctl service list'."))
}

async fn fetch(client: &mut ServiceStateServiceClient<Channel>) -> Result<Vec<ServiceState>> {
    let request = tonic::Request::new(ListServiceStatesRequest {});

    let response = client.list_service_states(request).await?;

    Ok(response.into_inner().states)
}

fn print(states: &[ServiceState], console: &Console) -> Result<()> {
    if states.is_empty() {
        console.line(Role::Warn, "No services reported")?;
        return Ok(());
    }

    let mut table = Table::new().header(&COLUMNS);

    for row in rows(states) {
        let cells = row.each_ref().map(String::as_str);
        table = table.row(&cells);
    }

    console.table(&table)?;

    Ok(())
}

fn rows(states: &[ServiceState]) -> Vec<[String; 3]> {
    states
        .iter()
        .map(|state| {
            [
                state.name.clone(),
                state.status.clone(),
                state.restarts.to_string(),
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(name: &str, status: &str, restarts: u32) -> ServiceState {
        ServiceState {
            name: name.to_owned(),
            status: status.to_owned(),
            restarts,
        }
    }

    #[test]
    fn rows_map_every_state_in_the_reported_order() {
        // ARRANGE
        let states = [
            state("alpha", "ready", 0),
            state("beta", "degraded", 3),
            state("gamma", "starting", 1),
        ];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(rows.len(), states.len());
        assert_eq!(
            rows[0],
            ["alpha".to_owned(), "ready".to_owned(), "0".to_owned()]
        );
        assert_eq!(
            rows[1],
            ["beta".to_owned(), "degraded".to_owned(), "3".to_owned()]
        );
        assert_eq!(
            rows[2],
            ["gamma".to_owned(), "starting".to_owned(), "1".to_owned()]
        );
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
            state("alpha", "ready", 0),
            state("beta", "degraded", 3),
            state("gamma", "starting", 1),
        ];

        // ACT
        let found = select(&states, "beta");
        let superstring = select(&states, "alphaa");

        // ASSERT
        let found = found.expect("beta should be selected");
        assert_eq!(found.name, "beta");
        assert_eq!(found.status, "degraded");
        assert!(superstring.unwrap_err().to_string().contains("alphaa"));
    }

    #[test]
    fn select_rejects_an_unknown_name() {
        // ARRANGE
        let states = [state("alpha", "ready", 0)];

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
        let states: [ServiceState; 0] = [];

        // ACT
        let rows = rows(&states);

        // ASSERT
        assert_eq!(rows, Vec::<[String; 3]>::new());
    }
}
