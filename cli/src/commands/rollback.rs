use core::time::Duration;

use anyhow::Result;
use api::provision::config::Rollback;
use api::route::Method;
use api_http::client::Client;
use clap::Subcommand;
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

use crate::format::time;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Subcommand)]
pub enum Action {
    History {
        #[arg(long, short, default_value = "10")]
        limit: u32,
    },
}

/// Handles rollback subcommands.
///
/// # Errors
///
/// Returns an error when the request fails or output cannot be written.
pub async fn handle(client: &mut Client, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::History { limit } => history(client, limit, console).await,
    }
}

async fn history(client: &mut Client, limit: u32, console: &Console) -> Result<()> {
    let path = format!("/v1/rollback/history?limit={limit}");
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let Rollback { entries } = client.call(request, REQUEST_TIMEOUT).await?;

    if entries.is_empty() {
        console.line(Role::Muted, "No rollback history found.")?;

        return Ok(());
    }

    let table = entries.iter().fold(
        Table::new().header(&["ROLLED BACK AT", "UPDATE ID", "FAILED IMAGE", "REASON"]),
        |table, entry| {
            table.row(&[
                &time::format_timestamp(entry.rolled_back_at),
                &entry.update_id,
                &entry.failed_version,
                &entry.reason,
            ])
        },
    );

    console.table(&table)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::REQUEST_TIMEOUT;

    #[test]
    fn rollback_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }
}
