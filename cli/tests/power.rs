//! Integration tests for the `power` HTTP commands.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response};
    use muakctl::commands::power::{reboot, shutdown};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn power_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let expected = parts.method.as_str() == "POST"
            && matches!(parts.uri.path(), "/v1/power/reboot" | "/v1/power/shutdown");
        if !expected {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(Ok(api_http::json::no_content()))
    }

    #[tokio::test]
    async fn reboot_and_shutdown_expect_no_content() {
        // ARRANGE
        let server = MockHttpServer::start(power_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let reboot_result = reboot(&mut client, &console).await;
        let shutdown_result = shutdown(&mut client, &console, true).await;

        // ASSERT
        reboot_result.expect("reboot should succeed");
        shutdown_result.expect("shutdown should succeed");
        server.shutdown().await;
    }
}
