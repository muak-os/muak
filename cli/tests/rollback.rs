//! Integration tests for the `rollback` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api::provision::config::{Rollback, RollbackEntry};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::rollback::{Action, handle};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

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

    #[tokio::test]
    async fn rollback_history_fetches_typed_entries() {
        // ARRANGE
        let server = MockHttpServer::start(rollback_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, Action::History { limit: 10 }, &console).await;

        // ASSERT
        result.expect("rollback history should succeed");
        server.shutdown().await;
    }
}
