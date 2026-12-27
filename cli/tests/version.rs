//! Integration tests for the `version` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api::version::Info;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::version::{fetch_server, handle};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn version_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET" || parts.uri.path() != "/v1/version" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Info {
                version: "v1.2.3".to_owned(),
            },
        ))
    }

    fn failing_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(Err(ApiError::unavailable("offline")))
    }

    #[tokio::test]
    async fn version_command_reads_typed_info() {
        // ARRANGE
        let server = MockHttpServer::start(version_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let version = fetch_server(&mut client).await;
        let result = handle(&mut client, &console).await;

        // ASSERT
        assert_eq!(version.as_deref(), Some("v1.2.3"));
        result.expect("version command should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn version_command_tolerates_fetch_errors() {
        // ARRANGE
        let server = MockHttpServer::start(failing_handler);
        let mut client = server.connect().await;

        // ACT
        let version = fetch_server(&mut client).await;

        // ASSERT
        assert!(version.is_none());
        server.shutdown().await;
    }
}
