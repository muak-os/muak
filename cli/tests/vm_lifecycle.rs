//! Integration tests for the `vm` lifecycle HTTP commands.

pub mod common;

#[cfg(test)]
mod tests {
    use anyhow::{Error as AnyhowError, Result};
    use api::error::{ApiError, Code};
    use api::vm::StopRequest;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response};
    use muakctl::commands::vm::lifecycle::{handle_delete, handle_start, handle_stop};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn validate_stop(stop: &StopRequest) -> Result<(), ApiError> {
        if stop.force {
            Ok(())
        } else {
            Err(ApiError::invalid_request("force must be true"))
        }
    }

    async fn lifecycle_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let method = request.method().as_str().to_owned();
        let path = request.uri().path().to_owned();

        match (method.as_str(), path.as_str()) {
            ("POST", "/v1/vms/vm-1/start") | ("DELETE", "/v1/vms/vm-1") => {
                Ok(api_http::json::no_content())
            }
            ("POST", "/v1/vms/vm-1/stop") => {
                let stop: StopRequest = api_http::json::read(request).await?;
                validate_stop(&stop)?;

                Ok(api_http::json::no_content())
            }
            _ => Err(ApiError::invalid_request("unexpected request")),
        }
    }

    async fn failing_handler(_request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::conflict("VM is not running"))
    }

    fn find_api_error(error: &AnyhowError) -> &ApiError {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("context-wrapped API error")
    }

    #[tokio::test]
    async fn lifecycle_commands_expect_no_content_and_send_stop_body() {
        // ARRANGE
        let server = MockHttpServer::start(lifecycle_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let start = handle_start(&mut client, "vm-1".to_owned(), &console).await;
        let stop = handle_stop(&mut client, "vm-1".to_owned(), true, &console).await;
        let delete = handle_delete(&mut client, "vm-1".to_owned(), &console).await;

        // ASSERT
        start.expect("start should succeed");
        stop.expect("stop should succeed");
        delete.expect("delete should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn lifecycle_commands_propagate_api_errors() {
        // ARRANGE
        let server = MockHttpServer::start(failing_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle_stop(&mut client, "vm-1".to_owned(), false, &console)
            .await
            .expect_err("stop conflict must fail");

        // ASSERT
        assert_eq!(find_api_error(&error).code(), Code::Conflict);
        server.shutdown().await;
    }
}
