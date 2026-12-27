//! Integration tests for the `vm list` HTTP command.

pub mod common;

#[cfg(test)]
mod tests {
    use anyhow::Result;
    use api::error::{ApiError, Code};
    use api::vm::{Config, Disk, DiskUsage, Hypervisor, Info, List, State};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::vm::list::handle;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    fn sample_info() -> Info {
        Info {
            vm_id: "vm-1".to_owned(),
            name: "vm-one".to_owned(),
            state: State::Running,
            config: Config {
                name: "vm-one".to_owned(),
                cpus: 2,
                memory_mb: 512,
                kernel: "kernel".to_owned(),
                initrd: String::new(),
                cmdline: "console=ttyS0".to_owned(),
                disks: vec![Disk {
                    path: "disk0".to_owned(),
                    readonly: false,
                }],
                hypervisor: Hypervisor::CloudHypervisor,
                root_disk_size_mb: 1024,
            },
            pid: 42,
            created_at: 10,
            started_at: 11,
            tap_device: "tap-1".to_owned(),
            mac_address: "02:00:00:00:00:01".to_owned(),
            disk_usage: Some(DiskUsage {
                used_bytes: 10,
                quota_bytes: 100,
                usage_percent: 10.0,
            }),
        }
    }

    async fn list_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET" || request.uri().path() != "/v1/vms" {
            return Err(ApiError::invalid_request("unexpected request"));
        }

        api_http::json::response(
            StatusCode::OK,
            &List {
                vms: vec![sample_info()],
            },
        )
    }

    async fn empty_list_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET" || request.uri().path() != "/v1/vms" {
            return Err(ApiError::invalid_request("unexpected request"));
        }

        api_http::json::response(StatusCode::OK, &List { vms: Vec::new() })
    }

    async fn failing_handler(_request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::internal("backend failure"))
    }

    #[tokio::test]
    async fn list_renders_typed_vms() {
        // ARRANGE
        let server = MockHttpServer::start(list_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, &console).await;

        // ASSERT
        result.expect("list should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn list_handles_no_vms() {
        // ARRANGE
        let server = MockHttpServer::start(empty_list_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, &console).await;

        // ASSERT
        result.expect("empty list should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn list_propagates_api_errors() {
        // ARRANGE
        let server = MockHttpServer::start(failing_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, &console)
            .await
            .expect_err("backend failure must fail");

        // ASSERT
        let api_error = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("context-wrapped API error");
        assert_eq!(api_error.code(), Code::Internal);
        server.shutdown().await;
    }
}
