//! Integration tests for the `logs` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::{Pending, Ready};
    use core::time::Duration;

    use api::error::{ApiError, Code};
    use api::log::{Entries, Entry, Level, Stream};
    use api_http::body::Body;
    use hyper::body::{Bytes, Incoming};
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::logs::{follow_with_timeout, handle};
    use tokio::sync::mpsc;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn get_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let uri = parts.uri;
        if uri.path() != "/v1/logs" || uri.query() != Some("service=kernel&tail=2") {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request URI")));
        }
        let entries = vec![
            Entry {
                timestamp: 1,
                service: "kernel".to_owned(),
                stream: Stream::Stdout,
                message: "first".to_owned(),
                level: Level::Debug,
            },
            Entry {
                timestamp: 2,
                service: "kernel".to_owned(),
                stream: Stream::Stderr,
                message: "second".to_owned(),
                level: Level::Info,
            },
        ];

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Entries { entries },
        ))
    }

    fn follow_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let uri = parts.uri;
        if uri.path() != "/v1/logs/follow" || uri.query() != Some("service=kernel") {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request URI")));
        }
        let (tx, rx) = mpsc::channel(4);
        tokio::spawn(async move {
            let _first = tx
                .send(Bytes::from_static(
                    b"{\"timestamp\":1,\"service\":\"kernel\",\"stream\":\"stdout\",\"message\":\"live\",\"level\":\"info\"}\n",
                ))
                .await;
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _second = tx
                .send(Bytes::from_static(
                    b"{\"timestamp\":2,\"service\":\"kernel\",\"stream\":\"stdout\",\"message\":\"live2\",\"level\":\"warn\"}\n",
                ))
                .await;
        });

        core::future::ready(Ok(api_http::ndjson::response(rx)))
    }

    fn stalled_handler(_request: Request<Incoming>) -> Pending<Result<Response<Body>, ApiError>> {
        core::future::pending()
    }

    #[tokio::test]
    async fn http_get_sends_strict_query_and_succeeds() {
        // ARRANGE
        let server = MockHttpServer::start(get_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(
            &mut client,
            Some("kernel".to_owned()),
            Some(2),
            false,
            Some(Level::Debug),
            &console,
        )
        .await;

        // ASSERT
        result.expect("logs get should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn http_follow_streams_ndjson_until_close() {
        // ARRANGE
        let server = MockHttpServer::start(follow_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(
            &mut client,
            Some("kernel".to_owned()),
            None,
            true,
            None,
            &console,
        )
        .await;

        // ASSERT
        result.expect("logs follow should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn follow_timeout_maps_to_api_timeout() {
        // ARRANGE
        let server = MockHttpServer::start(stalled_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let error = follow_with_timeout(
            &mut client,
            "/v1/logs/follow",
            None,
            &console,
            Duration::from_millis(20),
        )
        .await
        .expect_err("stalled follow must time out");
        drop(server);

        // ASSERT
        let api_error = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("context-wrapped API error");
        assert_eq!(api_error.code(), Code::Timeout);
    }
}
