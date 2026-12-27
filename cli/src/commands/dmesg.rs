//! `dmesg` command implementation over the HTTP/2 JSON API.

use anyhow::Result;
use api_http::client::Client;
use tui::console::Console;

use crate::commands::logs;

/// Streams kernel logs.
pub(crate) async fn handle(client: &mut Client, follow: bool, console: &Console) -> Result<()> {
    logs::handle(
        client,
        Some("kernel".to_owned()),
        None,
        follow,
        None,
        console,
    )
    .await
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api::log::Entries;
    use api_http::body::Body;
    use hyper::body::{Bytes, Incoming};
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tokio::sync::mpsc;
    use tui::output::Flags;

    use super::*;

    fn kernel_get_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let uri = parts.uri;
        if uri.path() != "/v1/logs" || uri.query() != Some("service=kernel") {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request URI")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Entries { entries: vec![] },
        ))
    }

    fn kernel_follow_handler(
        request: Request<Incoming>,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let uri = parts.uri;
        if uri.path() != "/v1/logs/follow" || uri.query() != Some("service=kernel") {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request URI")));
        }
        let (tx, rx) = mpsc::channel(1);
        tokio::spawn(async move {
            let _line = tx
                .send(Bytes::from_static(
                    b"{\"timestamp\":1,\"service\":\"kernel\",\"stream\":\"stdout\",\"message\":\"line\",\"level\":\"info\"}\n",
                ))
                .await;
        });

        core::future::ready(Ok(api_http::ndjson::response(rx)))
    }

    #[tokio::test]
    async fn dmesg_requests_kernel_service_logs() {
        // ARRANGE
        let server = MockHttpServer::start(kernel_get_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, false, &console).await;

        // ASSERT
        result.expect("dmesg should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn dmesg_follow_requests_kernel_service_stream() {
        // ARRANGE
        let server = MockHttpServer::start(kernel_follow_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, true, &console).await;

        // ASSERT
        result.expect("dmesg follow should succeed");
        server.shutdown().await;
    }
}
