//! Config history and diff inspection.

use anyhow::{Context as _, Result};
use api::provision::config::{History, HistoryEntry};
use api_http::client::provision;
use tui::console::Console;
use tui::style::Role;
use tui::table::{Cell, Table};

use crate::client::connection::Connection;
use crate::commands::config::REQUEST_TIMEOUT;
use crate::format::time;

/// Prints the config change history.
///
/// # Errors
///
/// Returns an error when the request fails or output cannot be written.
pub async fn history(connection: &mut Connection, limit: u32, console: &Console) -> Result<()> {
    let client = connection.connect().await?;
    let History { entries } = provision::config_history(client, limit, REQUEST_TIMEOUT).await?;

    if entries.is_empty() {
        console.line(Role::Muted, "No config history found.")?;

        return Ok(());
    }

    let table = entries.iter().fold(
        Table::new().header(&["TIMESTAMP", "UPDATE ID", "KIND", "AUTHOR", "REASON"]),
        |table, entry| {
            table.row(&[
                &time::format_timestamp(entry.timestamp),
                &entry.update_id,
                &entry.change_kind,
                &entry.author,
                &entry.reason,
            ])
        },
    );

    console.table(&table)?;

    Ok(())
}

pub(crate) async fn diff(
    connection: &mut Connection,
    from: Option<String>,
    to: Option<String>,
    console: &Console,
) -> Result<()> {
    let (from, to) = match (from, to) {
        (Some(from_id), Some(to_id)) => {
            let before = super::fetch_snapshot(connection, &from_id).await?;
            let after = super::fetch_snapshot(connection, &to_id).await?;

            (before, after)
        }
        (None, Some(to_id)) => {
            let entries = fetch_history(connection).await?;
            let predecessor = entries
                .iter()
                .skip_while(|entry| entry.update_id != to_id)
                .nth(1)
                .map(|entry| entry.update_id.as_str());

            if let Some(prev) = predecessor {
                let before = super::fetch_snapshot(connection, prev).await?;
                let after = super::fetch_snapshot(connection, &to_id).await?;

                (before, after)
            } else {
                console.line(Role::Muted, "No previous entry to compare against.")?;

                return Ok(());
            }
        }
        _ => {
            return Err(anyhow::anyhow!(
                "Specify --to <update-id>, or both --from <update-id> --to <update-id>."
            ));
        }
    };

    let changes = config::system::diff(&from, &to).context("Failed to diff configs")?;

    if changes.is_empty() {
        console.line(Role::Muted, "No differences found.")?;

        return Ok(());
    }

    let mut table = Table::new().header(&["FIELD", "BEFORE", "AFTER"]);
    for (field, before, after) in changes {
        table = table.row_cells(vec![
            Cell::plain(field),
            Cell::styled(before, console.style(Role::Negative)),
            Cell::styled(after, console.style(Role::Positive)),
        ]);
    }

    console.table(&table)?;

    Ok(())
}

async fn fetch_history(connection: &mut Connection) -> Result<Vec<HistoryEntry>> {
    let client = connection.connect().await?;
    let History { entries } = provision::config_history(client, 0, REQUEST_TIMEOUT).await?;

    Ok(entries)
}
