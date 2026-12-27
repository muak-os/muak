//! Integration tests for the `install` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use anyhow::Error as AnyhowError;
    use api::error::ApiError;
    use api::provision::install::{Plan, PlannedPartition};
    use api_http::body::Body;
    use config::user::ClientConfig;
    use hyper::body::{Bytes, Incoming};
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::failure::Failure;
    use muakctl::commands::install::{Options, handle};
    use tempfile::TempDir;
    use tokio::sync::mpsc;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn failure_code(error: &AnyhowError) -> Option<i32> {
        error.downcast_ref::<Failure>().map(Failure::code)
    }

    fn ndjson_events(events: &'static [u8]) -> Response<Body> {
        let (tx, rx) = mpsc::channel(1);
        let _task = tokio::spawn(async move {
            let _sent = tx.send(Bytes::from_static(events)).await;
        });

        api_http::ndjson::response(rx)
    }

    fn install_handler(
        events: &'static [u8],
    ) -> impl Fn(Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> + Clone {
        move |request: Request<Incoming>| {
            let (parts, _body) = request.into_parts();
            let key = (parts.method.as_str(), parts.uri.path());

            match key {
                ("POST", "/v1/install/plan") => core::future::ready(api_http::json::response(
                    StatusCode::OK,
                    &Plan {
                        system_disk: None,
                        wipe: false,
                        partitions: Vec::<PlannedPartition>::new(),
                    },
                )),
                ("POST", "/v1/install") => core::future::ready(Ok(ndjson_events(events))),
                (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
            }
        }
    }

    fn install_args(dir: &TempDir) -> Options {
        let path = dir.path().join("config.toml");
        let raw = format!(
            "{}\n[disk]\ndevice = \"/dev/sda\"\n",
            config::system::serialize_default().replace("version = \"\"", "version = \"v1.0.0\"")
        );
        std::fs::write(&path, raw).expect("write config");

        Options {
            force: false,
            config: path,
            dry_run: false,
            allow_system_disk: false,
        }
    }

    #[tokio::test]
    async fn install_failed_event_is_incomplete_exit_five() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let events =
            b"{\"type\":\"failed\",\"error\":{\"code\":\"internal\",\"message\":\"disk error\"}}\n";
        let server = MockHttpServer::start(install_handler(events));
        let mut connection = server.connect().await;
        let mut config = ClientConfig::default();
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(
            &mut connection,
            install_args(&dir),
            "127.0.0.1:1",
            &mut config,
            &console,
        )
        .await
        .expect_err("failed install must exit incomplete");

        // ASSERT
        assert_eq!(failure_code(&error), Some(5_i32));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn install_stream_without_terminal_is_incomplete_exit_five() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let events = b"{\"type\":\"message\",\"message\":\"working\"}\n";
        let server = MockHttpServer::start(install_handler(events));
        let mut connection = server.connect().await;
        let mut config = ClientConfig::default();
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(
            &mut connection,
            install_args(&dir),
            "127.0.0.1:1",
            &mut config,
            &console,
        )
        .await
        .expect_err("missing terminal must exit incomplete");

        // ASSERT
        assert_eq!(failure_code(&error), Some(5_i32));
        server.shutdown().await;
    }
}
