use core::time::Duration;

use anyhow::Result;
use api::route::Method;
use api::vm::{Config, CreateRequest, CreateResponse};
use api_http::client::Client;
use tui::console::Console;
use tui::live::steps::Steps;

use super::{REQUEST_TIMEOUT, spec};
use crate::client::upload;

pub(super) const CREATE_TIMEOUT: Duration = Duration::from_secs(3600);

/// Parameters for creating a new VM.
pub struct VmSpec {
    /// Name assigned to the new VM.
    pub name: String,
    /// Kernel command line passed to the guest.
    pub cmdline: Option<String>,
    /// Path to the kernel image to upload and boot.
    pub kernel: Option<String>,
    /// Path to the initrd image to upload and boot.
    pub initrd: Option<String>,
    /// Hypervisor selecting the VMM (firecracker, cloud-hypervisor, or qemu).
    pub vmm: String,
    /// Number of virtual CPUs.
    pub cpus: u32,
    /// Guest memory in MiB.
    pub memory: u64,
    /// Paths to the disk images to upload.
    pub disk: Vec<String>,
    /// Root disk size in MiB.
    pub disk_size: u64,
}

/// Creates a new VM with the specified configuration.
///
/// # Errors
///
/// Returns an error when validation fails, the API request fails, or file
/// upload fails.
pub async fn handle(client: &mut Client, args: VmSpec, console: &Console) -> Result<()> {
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

    #[test]
    fn create_timeout_is_one_hour() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(super::CREATE_TIMEOUT, Duration::from_secs(3600));
    }
}
