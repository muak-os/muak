//! QEMU process driver.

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
            binary_path: binary_path().to_owned(),
        }
    }

    pub(crate) fn start(&self, config: &VmStartConfig) -> Result<VmProcess> {
        let mut cmd = Command::new(&self.binary_path);

        cmd.arg("-enable-kvm");
        cmd.arg("-cpu").arg("host");
        cmd.arg("-m").arg(format!("{}M", config.memory_mb));
        cmd.arg("-smp").arg(config.cpus.to_string());
        cmd.arg("-kernel").arg(&config.kernel);
        cmd.arg("-append").arg(&config.cmdline);
        cmd.arg("-nographic");
        cmd.arg("-serial")
            .arg(format!("file:{}", config.serial_log_path.display()));

        #[cfg(target_arch = "aarch64")]
        {
            cmd.arg("-machine").arg("virt,gic-version=3");
        }

        if let Some(initrd) = config.initrd.as_ref() {
            cmd.arg("-initrd").arg(initrd);
        }

        cmd.arg("-netdev").arg(format!(
            "tap,id=net0,ifname={},script=no,downscript=no",
            config.tap_device
        ));
        cmd.arg("-device").arg(format!(
            "virtio-net-pci,netdev=net0,mac={}",
            config.mac_address
        ));

        for (i, disk) in config.disks.iter().enumerate() {
            cmd.arg("-drive").arg(format!(
                "file={},format=raw,if=none,id=disk{}{}",
                disk.path.display(),
                i,
                readonly_flag(disk.readonly)
            ));
            cmd.arg("-device")
                .arg(format!("virtio-blk-pci,drive=disk{i}"));
        }

        if let Some(persistent_disk) = config.persistent_disk.as_ref() {
            let disk_idx = config.disks.len();
            cmd.arg("-drive").arg(format!(
                "file={},format=raw,if=none,id=disk{disk_idx}",
                persistent_disk.display(),
            ));
            cmd.arg("-device")
                .arg(format!("virtio-blk-pci,drive=disk{disk_idx}"));
        }

        cmd.arg("-no-reboot");

        let child = cmd.spawn()?;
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

fn binary_path() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "/usr/bin/qemu-system-aarch64",
        _ => "/usr/bin/qemu-system-x86_64",
    }
}
