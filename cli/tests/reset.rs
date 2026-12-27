//! Integration tests for the `reset` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::{ApiError, Code};
    use api::provision::config::Document;
    use api::provision::disks::{Info as DiskInfo, List, Partition as PartitionInfo};
    use api_http::body::Body;
    use config::user::{ClientConfig, ServerContext};
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::client::connection::Connection;
    use muakctl::commands::reset::{config_installed, handle};
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn partition(name: &str, gpt_name: &str, mount_point: &str) -> PartitionInfo {
        PartitionInfo {
            number: 1,
            start_sector: 2048,
            size_bytes: GIB,
            name: name.to_owned(),
            path: format!("/dev/{name}"),
            fstype: "ext4".to_owned(),
            gpt_name: gpt_name.to_owned(),
            mount_point: mount_point.to_owned(),
            in_use: true,
        }
    }

    fn disk(name: &str, partitions: Vec<PartitionInfo>) -> DiskInfo {
        DiskInfo {
            name: name.to_owned(),
            path: format!("/dev/{name}"),
            size_bytes: GIB,
            model: "Model".to_owned(),
            removable: false,
            read_only: false,
            partitions,
            serial: "Serial".to_owned(),
            wwid: "Wwid".to_owned(),
            bus_path: String::new(),
            subsystem: String::new(),
            rotational: true,
            cdrom: false,
            symlinks: Vec::new(),
            is_system: true,
        }
    }

    fn reset_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/config") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &Document {
                    config: "host = {}".to_owned(),
                },
            )),
            ("GET", "/v1/disks") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &List {
                    disks: vec![disk("sda", vec![partition("sda2", "STATE", "")])],
                },
            )),
            ("POST", "/v1/reset") => core::future::ready(Ok(api_http::json::no_content())),
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    fn uninstalled_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/config") => {
                core::future::ready(Err(ApiError::not_installed("not installed")))
            }
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    #[tokio::test]
    async fn dry_run_detects_installed_from_config_response() {
        // ARRANGE
        let installed_server = MockHttpServer::start(reset_handler);
        let mut installed_client = installed_server.connect().await;
        let missing_server = MockHttpServer::start(uninstalled_handler);
        let mut missing_client = missing_server.connect().await;

        // ACT
        let installed = config_installed(&mut installed_client).await;
        let missing = config_installed(&mut missing_client).await;

        // ASSERT
        assert!(installed.expect("installed"));
        assert!(!missing.expect("missing"));
        installed_server.shutdown().await;
        missing_server.shutdown().await;
    }

    #[tokio::test]
    async fn reset_dry_run_and_actual_reset_use_http_endpoints() {
        // ARRANGE
        let server = MockHttpServer::start(reset_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let dry_run = handle(&mut client, true, true, None, &console).await;
        let actual = handle(&mut client, false, true, None, &console).await;

        // ASSERT
        dry_run.expect("dry run should succeed");
        actual.expect("reset should succeed");
        server.shutdown().await;
    }

    fn reset_failure_handler(
        request: Request<Incoming>,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("POST", "/v1/reset") => core::future::ready(Err(ApiError::internal("reset failed"))),
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    #[tokio::test]
    async fn reset_failure_returns_a_contextualized_error() {
        // ARRANGE
        let server = MockHttpServer::start(reset_failure_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, false, true, None, &console)
            .await
            .expect_err("reset failure must error");

        // ASSERT
        assert!(
            error
                .to_string()
                .contains("Failed to send factory reset request")
        );
        assert_eq!(
            error
                .chain()
                .find_map(|cause| cause.downcast_ref::<ApiError>())
                .map(ApiError::code),
            Some(Code::Internal)
        );
        server.shutdown().await;
    }

    #[tokio::test]
    async fn late_connect_failure_keeps_reset_request_context() {
        // ARRANGE
        let context = ServerContext {
            endpoint: "127.0.0.1:1".to_owned(),
            ca: None,
            crt: None,
            key: None,
        };
        let mut connection = Connection::context(context);
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut connection, false, true, None, &console)
            .await
            .expect_err("connect failure must error");

        // ASSERT
        assert!(
            error
                .to_string()
                .contains("Failed to send factory reset request")
        );
    }

    #[tokio::test]
    async fn successful_reset_removes_the_requested_context() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");
        let path_text = path.to_str().expect("config path").to_owned();
        // SAFETY: nextest runs each test in its own process.
        unsafe {
            std::env::set_var("MUAK_CONFIG", &path_text);
        }
        let mut config = ClientConfig::default();
        config.add_context(
            "edge",
            ServerContext {
                endpoint: "edge:50051".to_owned(),
                ca: None,
                crt: None,
                key: None,
            },
        );
        config.save().expect("save config");
        let server = MockHttpServer::start(reset_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, false, true, Some("edge".to_owned()), &console).await;

        // ASSERT
        result.expect("reset should succeed");
        let loaded = ClientConfig::load().expect("reload config");
        assert!(loaded.get_context("edge").is_none());
        // SAFETY: nextest runs each test in its own process.
        unsafe {
            std::env::remove_var("MUAK_CONFIG");
        }
        server.shutdown().await;
    }
}
