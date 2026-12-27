use core::time::Duration;

use anyhow::Result;
use api::vm::{Config, CreateRequest, CreateResponse};
use api_http::client::vm;
use tui::console::Console;
use tui::live::steps::Steps;

use super::{REQUEST_TIMEOUT, spec};
use crate::client::connection::Connection;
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
pub async fn handle(connection: &mut Connection, args: VmSpec, console: &Console) -> Result<()> {
    let kernel = spec::validate_kernel(args.kernel.as_deref())?;
    spec::validate_initrd(args.initrd.as_deref())?;
    spec::validate_disks(&args.disk)?;

    let hypervisor = spec::parse_hypervisor(&args.vmm, console);
    let disks = spec::build_disk_configs(&args.disk);
    let config = spec::build_vm_config(&args, disks, hypervisor);

    let steps = console.steps()?;

    let vm_id = provision(connection, config, &args.name, &steps).await?;

    if let Err(e) = upload_vm_files(
        connection,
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
        cleanup_vm(connection, &vm_id, console).await;

        return Err(e);
    }

    if let Err(e) = start_vm(connection, &vm_id, &steps).await {
        steps.fail(format!("Start failed: {e}"));
        let _finish_result = steps.finish();
        cleanup_vm(connection, &vm_id, console).await;

        return Err(e);
    }

    steps.finish()?;

    Ok(())
}

// Creates VM on the server and returns VM ID.
async fn provision(
    connection: &mut Connection,
    config: Config,
    name: &str,
    steps: &Steps,
) -> Result<String> {
    steps.start(format!("Creating VM '{name}'..."));

    let client = connection.connect().await?;
    let response: CreateResponse =
        match vm::create(client, &CreateRequest { config }, CREATE_TIMEOUT).await {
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
    connection: &mut Connection,
    vm_id: &str,
    kernel: &str,
    initrd: Option<&str>,
    disks: &[String],
    steps: &Steps,
) -> Result<()> {
    upload_kernel(connection, vm_id, kernel, steps).await?;

    if let Some(initrd_path) = initrd {
        upload_initrd(connection, vm_id, initrd_path, steps).await?;
    }

    upload_disks(connection, vm_id, disks, steps).await?;

    Ok(())
}

// Uploads kernel file to the VM.
async fn upload_kernel(
    connection: &mut Connection,
    vm_id: &str,
    kernel: &str,
    steps: &Steps,
) -> Result<()> {
    steps.start(format!("Uploading kernel: {kernel}"));

    match upload::upload(connection, kernel, vm_id, Some("kernel")).await {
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
    connection: &mut Connection,
    vm_id: &str,
    initrd_path: &str,
    steps: &Steps,
) -> Result<()> {
    steps.start(format!("Uploading initrd: {initrd_path}"));

    match upload::upload(connection, initrd_path, vm_id, Some("initrd")).await {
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
    connection: &mut Connection,
    vm_id: &str,
    disks: &[String],
    steps: &Steps,
) -> Result<()> {
    for (i, disk_path) in disks.iter().enumerate() {
        let target_name = format!("disk{i}");
        steps.start(format!("Uploading disk: {disk_path}"));

        match upload::upload(connection, disk_path, vm_id, Some(&target_name)).await {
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
async fn start_vm(connection: &mut Connection, vm_id: &str, steps: &Steps) -> Result<()> {
    steps.start(format!("Starting VM {vm_id}..."));

    let client = connection.connect().await?;
    match vm::start(client, vm_id, CREATE_TIMEOUT).await {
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
async fn cleanup_vm(connection: &mut Connection, vm_id: &str, console: &Console) {
    let Ok(client) = connection.connect().await else {
        drop(console.warn("Failed to clean up VM: connection unavailable"));

        return;
    };

    if let Err(error) = vm::delete(client, vm_id, REQUEST_TIMEOUT).await {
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
