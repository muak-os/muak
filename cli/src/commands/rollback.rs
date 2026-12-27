use core::time::Duration;

use anyhow::Result;
use api::provision::config::Rollback;
use api_http::client::provision;
use clap::Subcommand;
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

use crate::client::connection::Connection;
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
pub async fn handle(connection: &mut Connection, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::History { limit } => history(connection, limit, console).await,
    }
}

async fn history(connection: &mut Connection, limit: u32, console: &Console) -> Result<()> {
    let client = connection.connect().await?;
    let Rollback { entries } = provision::rollback_history(client, limit, REQUEST_TIMEOUT).await?;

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
