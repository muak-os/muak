use anyhow::Result;
use api::route::Method;
use api::vm::StopRequest;
use api_http::client::Client;
use tui::console::Console;

use super::REQUEST_TIMEOUT;

/// Starts a VM.
pub(super) async fn handle_start(
    client: &mut Client,
    vm_id: String,
    console: &Console,
) -> Result<()> {
    let path = format!("/v1/vms/{vm_id}/start");
    let request = api_http::client::empty_request(Method::Post, &path)?;
    client.call_empty(request, REQUEST_TIMEOUT).await?;
    console.success(&format!("Started VM: {vm_id}"))?;

    Ok(())
}

/// Stops a VM.
pub(super) async fn handle_stop(
    client: &mut Client,
    vm_id: String,
    force: bool,
    console: &Console,
) -> Result<()> {
    let path = format!("/v1/vms/{vm_id}/stop");
    let request = api_http::client::json_request(Method::Post, &path, &StopRequest { force })?;
    client.call_empty(request, REQUEST_TIMEOUT).await?;
    console.success(&format!("Stopped VM: {vm_id}"))?;

    Ok(())
}

/// Deletes a VM.
pub(super) async fn handle_delete(
    client: &mut Client,
    vm_id: String,
    console: &Console,
) -> Result<()> {
    let path = format!("/v1/vms/{vm_id}");
    let request = api_http::client::empty_request(Method::Delete, &path)?;
    client.call_empty(request, REQUEST_TIMEOUT).await?;
    console.success(&format!("Deleted VM: {vm_id}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use anyhow::Error as AnyhowError;
    use api::error::{ApiError, Code};
    use api::vm::StopRequest;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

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
        let server = MockHttpServer::start(lifecycle_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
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
        let server = MockHttpServer::start(failing_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle_stop(&mut client, "vm-1".to_owned(), false, &console)
            .await
            .expect_err("stop conflict must fail");

        // ASSERT
        assert_eq!(find_api_error(&error).code(), Code::Conflict);
        server.shutdown().await;
    }

    #[test]
    fn lifecycle_uses_default_timeout() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }
}
