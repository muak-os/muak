//! Config history and diff inspection.

use anyhow::{Context as _, Result};
use api::provision::config::{History, HistoryEntry};
use api::route::Method;
use api_http::client::Client;
use tui::console::Console;
use tui::style::Role;
use tui::table::{Cell, Table};

use crate::commands::config::REQUEST_TIMEOUT;
use crate::format::time;

pub(crate) async fn history(client: &mut Client, limit: u32, console: &Console) -> Result<()> {
    let path = format!("/v1/config/history?limit={limit}");
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let History { entries } = client.call(request, REQUEST_TIMEOUT).await?;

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
    client: &mut Client,
    from: Option<String>,
    to: Option<String>,
    console: &Console,
) -> Result<()> {
    let (from, to) = match (from, to) {
        (Some(from_id), Some(to_id)) => {
            let before = super::fetch_snapshot(client, &from_id).await?;
            let after = super::fetch_snapshot(client, &to_id).await?;

            (before, after)
        }
        (None, Some(to_id)) => {
            let entries = fetch_history(client).await?;
            let predecessor = entries
                .iter()
                .skip_while(|entry| entry.update_id != to_id)
                .nth(1)
                .map(|entry| entry.update_id.as_str());

            if let Some(prev) = predecessor {
                let before = super::fetch_snapshot(client, prev).await?;
                let after = super::fetch_snapshot(client, &to_id).await?;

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

async fn fetch_history(client: &mut Client) -> Result<Vec<HistoryEntry>> {
    let request = api_http::client::empty_request(Method::Get, "/v1/config/history?limit=0")?;
    let History { entries } = client.call(request, REQUEST_TIMEOUT).await?;

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

    fn history_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET"
            || parts.uri.path() != "/v1/config/history"
            || parts.uri.query() != Some("limit=5")
        {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &History {
                entries: vec![HistoryEntry {
                    timestamp: 1_700_000_000,
                    update_id: "update-1".to_owned(),
                    author: "author".to_owned(),
                    change_kind: "update".to_owned(),
                    reason: "reason".to_owned(),
                }],
            },
        ))
    }

    #[tokio::test]
    async fn config_history_fetches_typed_entries() {
        // ARRANGE
        let server = MockHttpServer::start(history_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = history(&mut client, 5, &console).await;

        // ASSERT
        result.expect("config history should succeed");
        server.shutdown().await;
    }
}
