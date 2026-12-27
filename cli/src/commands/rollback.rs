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
pub(crate) async fn handle(client: &mut Client, action: Action, console: &Console) -> Result<()> {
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
    use core::future::Ready;

    use api::error::ApiError;
    use api::provision::config::RollbackEntry;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

    fn rollback_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET"
            || parts.uri.path() != "/v1/rollback/history"
            || parts.uri.query() != Some("limit=10")
        {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Rollback {
                entries: vec![RollbackEntry {
                    update_id: "update-1".to_owned(),
                    failed_version: "v2".to_owned(),
                    reason: "health check failed".to_owned(),
                    rolled_back_at: 1_700_000_000,
                }],
            },
        ))
    }

    #[test]
    fn rollback_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }

    #[tokio::test]
    async fn rollback_history_fetches_typed_entries() {
        // ARRANGE
        let server = MockHttpServer::start(rollback_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, Action::History { limit: 10 }, &console).await;

        // ASSERT
        result.expect("rollback history should succeed");
        server.shutdown().await;
    }
}
