use core::time::Duration;

use anyhow::Result;
use api::route::Method;
use api::vm::{Config, CreateRequest, CreateResponse};
use api_http::client::Client;
use tui::console::Console;
use tui::live::steps::Steps;

use super::REQUEST_TIMEOUT;
use super::spec::{self, VmSpec};
use crate::client::upload;

pub(super) const CREATE_TIMEOUT: Duration = Duration::from_secs(3600);

/// Creates a new VM with the specified configuration.
pub(super) async fn handle(client: &mut Client, args: VmSpec, console: &Console) -> Result<()> {
    let kernel = spec::validate_kernel(args.kernel.as_deref())?;
    spec::validate_initrd(args.initrd.as_deref())?;
    spec::validate_disks(&args.disk)?;

    let hypervisor = spec::parse_hypervisor(&args.vmm, console);
    let disks = spec::build_disk_configs(&args.disk);
    let config = spec::build_vm_config(&args, disks, hypervisor);

    let steps = console.steps()?;

    let vm_id = provision(client, config, &args.name, &steps).await?;

    if let Err(e) = upload_vm_files(
        client,
        &vm_id,
        &kernel,
        args.initrd.as_deref(),
        &args.disk,
        &steps,
    )
    .await
    {
        steps.fail(format!("Upload failed: {e}"));
        let _finish_result = steps.finish();
        cleanup_vm(client, &vm_id, console).await;

        return Err(e);
    }

    if let Err(e) = start_vm(client, &vm_id, &steps).await {
        steps.fail(format!("Start failed: {e}"));
        let _finish_result = steps.finish();
        cleanup_vm(client, &vm_id, console).await;

        return Err(e);
    }

    steps.finish()?;

    Ok(())
}

// Creates VM on the server and returns VM ID.
async fn provision(
    client: &mut Client,
    config: Config,
    name: &str,
    steps: &Steps,
) -> Result<String> {
    steps.start(format!("Creating VM '{name}'..."));

    let request =
        api_http::client::json_request(Method::Post, "/v1/vms", &CreateRequest { config })?;

    let response: CreateResponse = match client.call(request, CREATE_TIMEOUT).await {
        Ok(response) => response,
        Err(error) => {
            let msg = format!("Error creating VM: {}", error.message());
            steps.fail(msg);

            return Err(error.into());
        }
    };

    let vm_id = response.vm_id;
    let msg = format!("Created VM: {name} (ID: {vm_id})");
    steps.complete(&msg);

    Ok(vm_id)
}

// Uploads kernel, initrd, and disk files to the VM.
async fn upload_vm_files(
    client: &mut Client,
    vm_id: &str,
    kernel: &str,
    initrd: Option<&str>,
    disks: &[String],
    steps: &Steps,
) -> Result<()> {
    upload_kernel(client, vm_id, kernel, steps).await?;

    if let Some(initrd_path) = initrd {
        upload_initrd(client, vm_id, initrd_path, steps).await?;
    }

    upload_disks(client, vm_id, disks, steps).await?;

    Ok(())
}

// Uploads kernel file to the VM.
async fn upload_kernel(
    client: &mut Client,
    vm_id: &str,
    kernel: &str,
    steps: &Steps,
) -> Result<()> {
    steps.start(format!("Uploading kernel: {kernel}"));

    match upload::upload(client, kernel, vm_id, Some("kernel")).await {
        Ok(remote_path) => {
            steps.complete(format!("Uploaded kernel to: {remote_path}"));

            Ok(())
        }
        Err(e) => {
            steps.fail(format!("Error uploading kernel: {e}"));

            Err(e)
        }
    }
}

// Uploads initrd file to the VM.
async fn upload_initrd(
    client: &mut Client,
    vm_id: &str,
    initrd_path: &str,
    steps: &Steps,
) -> Result<()> {
    steps.start(format!("Uploading initrd: {initrd_path}"));

    match upload::upload(client, initrd_path, vm_id, Some("initrd")).await {
        Ok(remote_path) => {
            steps.complete(format!("Uploaded initrd to: {remote_path}"));

            Ok(())
        }
        Err(e) => {
            steps.fail(format!("Error uploading initrd: {e}"));

            Err(e)
        }
    }
}

// Uploads all disk files to the VM.
async fn upload_disks(
    client: &mut Client,
    vm_id: &str,
    disks: &[String],
    steps: &Steps,
) -> Result<()> {
    for (i, disk_path) in disks.iter().enumerate() {
        let target_name = format!("disk{i}");
        steps.start(format!("Uploading disk: {disk_path}"));

        match upload::upload(client, disk_path, vm_id, Some(&target_name)).await {
            Ok(remote_path) => {
                steps.complete(format!("Uploaded disk to: {remote_path}"));
            }
            Err(e) => {
                steps.fail(format!("Error uploading disk: {e}"));

                return Err(e);
            }
        }
    }

    Ok(())
}

// Starts the VM after files are uploaded.
async fn start_vm(client: &mut Client, vm_id: &str, steps: &Steps) -> Result<()> {
    steps.start(format!("Starting VM {vm_id}..."));

    let path = format!("/v1/vms/{vm_id}/start");
    let request = api_http::client::empty_request(Method::Post, &path)?;

    match client.call_empty(request, CREATE_TIMEOUT).await {
        Ok(()) => {
            steps.complete(format!("Started VM: {vm_id}"));

            Ok(())
        }
        Err(error) => {
            let msg = format!("Error starting VM: {}", error.message());
            steps.fail(msg);

            Err(error.into())
        }
    }
}

// Cleans up VM on failure.
async fn cleanup_vm(client: &mut Client, vm_id: &str, console: &Console) {
    let path = format!("/v1/vms/{vm_id}");
    let result = match api_http::client::empty_request(Method::Delete, &path) {
        Ok(request) => client.call_empty(request, REQUEST_TIMEOUT).await,
        Err(error) => Err(error),
    };

    if let Err(error) = result {
        drop(console.warn(&format!("Failed to clean up VM: {error}")));
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::io::Write as _;

    use api::error::ApiError;
    use api::vm::{CreateRequest, CreateResponse, Hypervisor, UploadResponse};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tempfile::NamedTempFile;
    use tui::output::Flags;

    use super::*;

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

    #[test]
    fn create_timeout_is_one_hour() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(CREATE_TIMEOUT, Duration::from_secs(3600));
    }

    #[tokio::test]
    async fn create_uploads_kernel_and_starts_vm() {
        // ARRANGE
        let kernel = kernel_file();
        let kernel_path = kernel.path().to_str().expect("kernel path").to_owned();
        let server = MockHttpServer::start(create_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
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
