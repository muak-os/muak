//! Integration tests for the `update` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::{ApiError, Code};
    use api::provision::config::Document;
    use api_http::body::Body;
    use config::system::Config;
    use hyper::body::{Bytes, Incoming};
    use hyper::{Request, Response, StatusCode};
    use muakctl::client::connection::Session;
    use muakctl::commands::failure::Failure;
    use muakctl::commands::update::handle;
    use tokio::sync::mpsc;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn installed_document() -> String {
        let mut config = Config::default();
        config.release.version = "v1.0.0".to_owned();

        config::system::serialize(&config).expect("serialize config")
    }

    fn config_document() -> Response<Body> {
        let body = Document {
            config: installed_document(),
        };

        api_http::json::response(StatusCode::OK, &body).expect("config response")
    }

    fn prepare_ndjson(events: &'static [u8]) -> Response<Body> {
        let (tx, rx) = mpsc::channel(1);
        let _task = tokio::spawn(async move {
            let _sent = tx.send(Bytes::from_static(events)).await;
        });

        api_http::ndjson::response(rx)
    }

    fn prepare_handler(
        events: &'static [u8],
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Clone {
        move |request: Request<Incoming>| {
            let (parts, _body) = request.into_parts();
            let key = (parts.method.as_str(), parts.uri.path());

            match key {
                ("GET", "/v1/config") => core::future::ready(Ok(config_document())),
                ("POST", "/v1/updates/prepare") => core::future::ready(Ok(prepare_ndjson(events))),
                (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
            }
        }
    }

    #[tokio::test]
    async fn prepare_failed_terminal_is_normal_error_not_incomplete() {
        // ARRANGE
        let events = b"{\"type\":\"failed\",\"error\":{\"code\":\"internal\",\"message\":\"prepare boom\"}}\n";
        let server = MockHttpServer::start(prepare_handler(events));
        let session = Session::Client(server.connect().await);
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(
            &session,
            Some("v2.0.0".to_owned()),
            None,
            false,
            false,
            &console,
        )
        .await
        .expect_err("failed prepare must error");

        // ASSERT
        assert!(error.downcast_ref::<Failure>().is_none());
        assert_eq!(
            error.downcast_ref::<ApiError>().map(ApiError::code),
            Some(Code::Internal)
        );
        server.shutdown().await;
    }

    #[tokio::test]
    async fn prepare_stream_without_terminal_is_normal_error() {
        // ARRANGE
        let events = b"{\"type\":\"message\",\"message\":\"pulling\"}\n";
        let server = MockHttpServer::start(prepare_handler(events));
        let session = Session::Client(server.connect().await);
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(
            &session,
            Some("v2.0.0".to_owned()),
            None,
            false,
            false,
            &console,
        )
        .await
        .expect_err("missing terminal must error");

        // ASSERT
        assert!(error.downcast_ref::<Failure>().is_none());
        assert!(error.to_string().contains("without completion"));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn prepare_already_current_succeeds_without_trigger() {
        // ARRANGE
        let events = b"{\"type\":\"already_current\",\"message\":\"up to date\"}\n";
        let server = MockHttpServer::start(prepare_handler(events));
        let session = Session::Client(server.connect().await);
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(
            &session,
            Some("v2.0.0".to_owned()),
            None,
            false,
            false,
            &console,
        )
        .await;

        // ASSERT
        result.expect("already current should succeed");
        server.shutdown().await;
    }
}
