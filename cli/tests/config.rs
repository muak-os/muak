//! Integration tests for the `config` HTTP commands.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api::provision::config::Document;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::config::{Action, fetch_snapshot, handle};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn config_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let body = match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/config") => "current = true",
            ("GET", "/v1/config/default") => "default = true",
            ("GET", "/v1/config/snapshots/update-1") => "snapshot = true",
            _ => return core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        };

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Document {
                config: body.to_owned(),
            },
        ))
    }

    #[tokio::test]
    async fn config_commands_fetch_documents() {
        // ARRANGE
        let server = MockHttpServer::start(config_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let generate = handle(&mut client, Action::Generate, &console).await;
        let get = handle(
            &mut client,
            Action::Get {
                from: None,
                output: None,
            },
            &console,
        )
        .await;
        let snapshot = fetch_snapshot(&mut client, "update-1").await;

        // ASSERT
        generate.expect("generate should succeed");
        get.expect("get should succeed");
        assert_eq!(
            snapshot.expect("snapshot should succeed"),
            "snapshot = true"
        );
        server.shutdown().await;
    }
}
