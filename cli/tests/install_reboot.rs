//! Integration tests for install reboot verification.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::{Pending, Ready};
    use core::time::Duration;

    use api::error::ApiError;
    use api::provision::config::Document;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::client::connection::Session;
    use muakctl::commands::install::reboot::{fetch_config, wait};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn config_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET" || parts.uri.path() != "/v1/config" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Document {
                config: "host = {}".to_owned(),
            },
        ))
    }

    fn stalled_handler(_request: Request<Incoming>) -> Pending<Result<Response<Body>, ApiError>> {
        core::future::pending()
    }

    #[tokio::test]
    async fn fetch_config_expects_typed_document() {
        // ARRANGE
        let server = MockHttpServer::start(config_handler);
        let mut client = server.connect().await;

        // ACT
        let document = fetch_config(&mut client).await.expect("config document");

        // ASSERT
        assert_eq!(document.config, "host = {}");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn fetch_config_times_out_on_stalled_server() {
        // ARRANGE
        let server = MockHttpServer::start(stalled_handler);
        let mut client = server.connect().await;

        // ACT
        let result =
            tokio::time::timeout(Duration::from_millis(50), fetch_config(&mut client)).await;

        // ASSERT
        assert!(result.is_err(), "stalled poll must time out");
        drop(server);
    }

    #[tokio::test]
    async fn wait_completes_when_config_returns() {
        // ARRANGE
        let server = MockHttpServer::start(config_handler);
        let client = server.connect().await;
        let session = Session::Client(client);
        let console = Console::detect(Flags::default());
        let steps = console.steps().expect("steps");

        // ACT
        let result = wait(&session, &steps).await;

        // ASSERT
        result.expect("wait should complete");
        server.shutdown().await;
    }
}
