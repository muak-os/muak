//! Cloud Hypervisor process driver.

use core::num::NonZeroI32;

use anyhow::Result;
use tokio::process::Command;

use super::{VmProcess, VmStartConfig, child_pid, terminate};

pub(crate) struct Driver {
    binary_path: String,
}

impl Driver {
    pub(crate) fn new() -> Self {
        Self {
            binary_path: "/usr/bin/cloud-hypervisor".to_owned(),
        }
    }

    pub(crate) fn start(&self, config: &VmStartConfig) -> Result<VmProcess> {
        if !std::path::Path::new(&self.binary_path).exists() {
            anyhow::bail!("cloud-hypervisor binary not found at {}", self.binary_path);
        }

        if !config.kernel.exists() {
            anyhow::bail!("Kernel not found at {}", config.kernel.display());
        }

        if let Some(initrd) = config.initrd.as_ref()
            && !initrd.exists()
        {
            anyhow::bail!("Initrd not found at {}", initrd.display());
        }

        if let Some(parent) = config.serial_log_path.parent()
            && !parent.exists()
        {
            anyhow::bail!("Serial log directory not found: {}", parent.display());
        }

        if let Some(missing) = config.disks.iter().find(|disk| !disk.path.exists()) {
            anyhow::bail!("Disk not found at {}", missing.path.display());
        }

        if let Some(persistent_disk) = config.persistent_disk.as_ref()
            && !persistent_disk.exists()
        {
            anyhow::bail!("Persistent disk not found at {}", persistent_disk.display());
        }

        let mut cmd = Command::new(&self.binary_path);

        cmd.arg("--kernel").arg(&config.kernel);
        cmd.arg("--cmdline").arg(&config.cmdline);
        cmd.arg("--cpus").arg(format!("boot={}", config.cpus));
        cmd.arg("--memory")
            .arg(format!("size={}M", config.memory_mb));
        cmd.arg("--serial")
            .arg(format!("file={}", config.serial_log_path.display()));
        cmd.arg("--console").arg("off");

        if let Some(initrd) = config.initrd.as_ref() {
            cmd.arg("--initramfs").arg(initrd);
        }

        cmd.arg("--net").arg(format!(
            "tap={},mac={}",
            config.tap_device, config.mac_address
        ));

        for disk in &config.disks {
            let disk_arg = format!(
                "path={},image_type=raw{}",
                disk.path.display(),
                readonly_flag(disk.readonly)
            );
            cmd.arg("--disk").arg(disk_arg);
        }

        if let Some(persistent_disk) = config.persistent_disk.as_ref() {
            cmd.arg("--disk")
                .arg(format!("path={},image_type=raw", persistent_disk.display()));
        }

        let child = cmd.spawn().map_err(|e| {
            anyhow::anyhow!(
                "Failed to spawn cloud-hypervisor: {} (binary: {}, kernel: {})",
                e,
                self.binary_path,
                config.kernel.display()
            )
        })?;
        let pid = child_pid(child.id())?;

        Ok(VmProcess { pid })
    }

    pub(crate) fn stop(pid: NonZeroI32, force: bool) -> Result<()> {
        terminate(pid, force)
    }
}

const fn readonly_flag(readonly: bool) -> &'static str {
    if readonly { ",readonly=on" } else { "" }
}
