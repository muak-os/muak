use anyhow::Result;
use api::vm::{Config, Disk, Hypervisor};
use tui::console::Console;

/// Parameters for creating a new VM.
pub(super) struct VmSpec {
    pub name: String,
    pub cmdline: Option<String>,
    pub kernel: Option<String>,
    pub initrd: Option<String>,
    pub vmm: String,
    pub cpus: u32,
    pub memory: u64,
    pub disk: Vec<String>,
    pub disk_size: u64,
}

/// Validates the kernel file exists and returns its path.
pub(super) fn validate_kernel(kernel: Option<&str>) -> Result<String> {
    let kernel = kernel.ok_or_else(|| anyhow::anyhow!("--kernel is required"))?;

    if !std::path::Path::new(kernel).exists() {
        return Err(anyhow::anyhow!("kernel file not found: {kernel}"));
    }

    Ok(kernel.to_owned())
}

/// Validates the initrd file exists if specified.
pub(super) fn validate_initrd(initrd: Option<&str>) -> Result<()> {
    if let Some(path) = initrd
        && !std::path::Path::new(path).exists()
    {
        return Err(anyhow::anyhow!("initrd file not found: {path}"));
    }

    Ok(())
}

/// Validates all disk files exist.
pub(super) fn validate_disks(disks: &[String]) -> Result<()> {
    for disk_path in disks {
        if !std::path::Path::new(disk_path).exists() {
            return Err(anyhow::anyhow!("disk file not found: {disk_path}"));
        }
    }

    Ok(())
}

/// Parses a hypervisor string to an enum variant.
pub(super) fn parse_hypervisor(vmm: &str, console: &Console) -> Hypervisor {
    match vmm.to_lowercase().as_str() {
        "firecracker" | "fc" => Hypervisor::Firecracker,
        "cloud-hypervisor" | "cloud_hypervisor" | "ch" => Hypervisor::CloudHypervisor,
        "qemu" | "kvm" => Hypervisor::Qemu,
        other => {
            drop(console.warn(&format!("Unknown hypervisor '{other}', defaulting to QEMU")));

            Hypervisor::Qemu
        }
    }
}

/// Builds disk configuration from paths.
pub(super) fn build_disk_configs(disks: &[String]) -> Vec<Disk> {
    disks
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let readonly = path.to_lowercase().ends_with(".iso");

            Disk {
                path: format!("disk{i}"),
                readonly,
            }
        })
        .collect()
}

/// Builds VM configuration from parameters.
pub(super) fn build_vm_config(args: &VmSpec, disks: Vec<Disk>, hypervisor: Hypervisor) -> Config {
    Config {
        name: args.name.clone(),
        cpus: args.cpus,
        memory_mb: args.memory,
        kernel: "kernel".to_owned(),
        initrd: if args.initrd.is_some() {
            "initrd".to_owned()
        } else {
            String::new()
        },
        cmdline: args.cmdline.clone().unwrap_or_default(),
        disks,
        hypervisor,
        root_disk_size_mb: args.disk_size,
    }
}
