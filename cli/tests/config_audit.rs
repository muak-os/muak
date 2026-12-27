//! Integration tests for the `config` history and diff commands.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api::provision::config::{History, HistoryEntry};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::config::audit::history;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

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
        let server = MockHttpServer::start(history_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = history(&mut client, 5, &console).await;

        // ASSERT
        result.expect("config history should succeed");
        server.shutdown().await;
    }
}
