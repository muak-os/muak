//! Integration tests for connection preflight handling.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use anyhow::Result;
    use api::error::ApiError;
    use api::version::Info;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::client::connection::run_http_version_preflight;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn version_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.uri.path() != "/v1/version" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected URI")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Info {
                version: "0.0.0-other".to_owned(),
            },
        ))
    }

    fn failing_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(Err(ApiError::unavailable("offline")))
    }

    #[tokio::test]
    async fn version_preflight_ignores_fetch_errors() {
        // ARRANGE
        let server = MockHttpServer::start(failing_handler);
        let client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        run_http_version_preflight(client, &console).await;

        // ASSERT
        server.shutdown().await;
    }

    #[tokio::test]
    async fn version_preflight_handles_successful_fetch() {
        // ARRANGE
        let server = MockHttpServer::start(version_handler);
        let client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        run_http_version_preflight(client, &console).await;

        // ASSERT
        server.shutdown().await;
    }
}
