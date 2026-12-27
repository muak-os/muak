//! Integration tests for the `vm create` HTTP flow.

pub mod common;

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use anyhow::Result;
    use api::error::ApiError;
    use api::vm::{CreateRequest, CreateResponse, Hypervisor, UploadResponse};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl::commands::vm::create::{VmSpec, handle};
    use tempfile::NamedTempFile;
    use tui::console::Console;
    use tui::output::Flags;

    use crate::common::http::MockHttpServer;

    const KERNEL_BYTES: &[u8] = b"kernel-bytes";

    fn kernel_file() -> NamedTempFile {
        let mut file = NamedTempFile::new().expect("temp kernel");
        file.write_all(KERNEL_BYTES).expect("write kernel");

        file
    }

    fn validate_create(create: &CreateRequest) -> Result<(), ApiError> {
        if create.config.name == "vm-one" && create.config.hypervisor == Hypervisor::Qemu {
            Ok(())
        } else {
            Err(ApiError::invalid_request("unexpected VM config"))
        }
    }

    fn validate_kernel_bytes(body: &[u8]) -> Result<(), ApiError> {
        if body == KERNEL_BYTES {
            Ok(())
        } else {
            Err(ApiError::invalid_request("unexpected kernel bytes"))
        }
    }

    async fn create_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        let method = request.method().as_str().to_owned();
        let path = request.uri().path().to_owned();
        let query = request.uri().query().map(str::to_owned);

        match (method.as_str(), path.as_str()) {
            ("POST", "/v1/vms") => {
                let create: CreateRequest = api_http::json::read(request).await?;
                validate_create(&create)?;

                api_http::json::response(
                    StatusCode::CREATED,
                    &CreateResponse {
                        vm_id: "vm-1".to_owned(),
                    },
                )
            }
            ("PUT", "/v1/vms/vm-1/files") if query.as_deref() == Some("filename=kernel") => {
                let body = api_http::upload::read_body(request.into_body(), 1024).await?;
                validate_kernel_bytes(&body)?;

                api_http::json::response(
                    StatusCode::CREATED,
                    &UploadResponse {
                        path: "/run/ephemeral/workloadd/vm-1/kernel".to_owned(),
                    },
                )
            }
            ("POST", "/v1/vms/vm-1/start") => Ok(api_http::json::no_content()),
            _ => Err(ApiError::invalid_request("unexpected request")),
        }
    }

    #[tokio::test]
    async fn create_uploads_kernel_and_starts_vm() {
        // ARRANGE
        let kernel = kernel_file();
        let kernel_path = kernel.path().to_str().expect("kernel path").to_owned();
        let server = MockHttpServer::start(create_handler);
        let mut client = server.connect().await;
        let console = Console::detect(Flags::default());
        let spec = VmSpec {
            name: "vm-one".to_owned(),
            cmdline: Some("console=ttyS0".to_owned()),
            kernel: Some(kernel_path),
            initrd: None,
            vmm: "qemu".to_owned(),
            cpus: 1,
            memory: 128,
            disk: Vec::new(),
            disk_size: 512,
        };

        // ACT
        let result = handle(&mut client, spec, &console).await;

        // ASSERT
        result.expect("create should succeed");
        server.shutdown().await;
    }
}
