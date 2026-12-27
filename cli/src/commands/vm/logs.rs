use anyhow::Result;
use api::route::Method;
use api::vm::SerialLog;
use api_http::client::Client;
use tui::console::Console;

use super::REQUEST_TIMEOUT;

/// Gets VM serial logs.
pub(super) async fn handle(
    client: &mut Client,
    vm_id: String,
    tail: i64,
    console: &Console,
) -> Result<()> {
    let path = format!("/v1/vms/{vm_id}/serial-log?tail_lines={tail}");
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let SerialLog { output } = client.call(request, REQUEST_TIMEOUT).await?;
    console.write(&output)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use api::error::{ApiError, Code};
    use api::vm::SerialLog;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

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
        let server = MockHttpServer::start(log_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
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
        let server = MockHttpServer::start(missing_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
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
