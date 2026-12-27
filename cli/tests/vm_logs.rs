//! Integration tests for the `vm logs` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use anyhow::Result;
    use api::error::{ApiError, Code};
    use api::vm::SerialLog;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::vm::logs::handle;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    async fn log_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET"
            || request.uri().path() != "/v1/vms/vm-1/serial-log"
            || request.uri().query() != Some("tail_lines=5")
        {
            return Err(ApiError::invalid_request("unexpected request"));
        }

        api_http::json::response(
            StatusCode::OK,
            &SerialLog {
                output: "line1\nline2\n".to_owned(),
            },
        )
    }

    async fn missing_handler(_request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::not_found("VM not found: vm-1"))
    }

    #[tokio::test]
    async fn serial_log_reads_typed_output() {
        // ARRANGE
        let server = MockHttpServer::start(log_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, "vm-1".to_owned(), 5, &console).await;

        // ASSERT
        result.expect("serial log should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn serial_log_propagates_api_errors() {
        // ARRANGE
        let server = MockHttpServer::start(missing_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, "vm-1".to_owned(), 0, &console)
            .await
            .expect_err("missing VM must fail");

        // ASSERT
        let api_error = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("context-wrapped API error");
        assert_eq!(api_error.code(), Code::NotFound);
        server.shutdown().await;
    }
}
