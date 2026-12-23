pub(crate) mod cloud_hypervisor;
pub(crate) mod firecracker;
pub(crate) mod qemu;

use core::num::NonZeroI32;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use cloud_hypervisor::Driver as CloudHypervisorDriver;
use firecracker::Driver as FirecrackerDriver;
use qemu::Driver as QemuDriver;
use rustix::process::{Pid, Signal, kill_process};

use crate::proto::vm::Hypervisor as HypervisorType;

#[derive(Debug, Clone)]
pub(crate) struct VmStartConfig {
    pub vm_id: String,
    pub cpus: u32,
    pub memory_mb: u64,
    pub kernel: PathBuf,
    pub initrd: Option<PathBuf>,
    pub cmdline: String,
    pub disks: Vec<DiskConfig>,
    pub tap_device: String,
    pub mac_address: String,
    pub serial_log_path: PathBuf,
    pub persistent_disk: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub(crate) struct DiskConfig {
    pub path: PathBuf,
    pub readonly: bool,
}

#[derive(Debug)]
pub(crate) struct VmProcess {
    pub pid: NonZeroI32,
}

pub(crate) enum Backend {
    Firecracker(FirecrackerDriver),
    CloudHypervisor(CloudHypervisorDriver),
    Qemu(QemuDriver),
}

impl Backend {
    pub(crate) async fn start(&self, config: &VmStartConfig) -> Result<VmProcess> {
        match *self {
            Backend::Firecracker(ref hypervisor) => hypervisor.start(config).await,
            Backend::CloudHypervisor(ref hypervisor) => hypervisor.start(config),
            Backend::Qemu(ref hypervisor) => hypervisor.start(config),
        }
    }

    pub(crate) fn stop(&self, pid: NonZeroI32, force: bool) -> Result<()> {
        match *self {
            Backend::Firecracker(_) => FirecrackerDriver::stop(pid, force),
            Backend::CloudHypervisor(_) => CloudHypervisorDriver::stop(pid, force),
            Backend::Qemu(_) => QemuDriver::stop(pid, force),
        }
    }
}

pub(crate) fn child_pid(id: Option<u32>) -> Result<NonZeroI32> {
    let raw = id.ok_or_else(|| anyhow::anyhow!("Failed to get child PID"))?;
    let pid = i32::try_from(raw)
        .ok()
        .and_then(NonZeroI32::new)
        .with_context(|| format!("Invalid child PID: {raw}"))?;

    Ok(pid)
}

pub(crate) fn terminate(pid: NonZeroI32, force: bool) -> Result<()> {
    let signal = if force { Signal::KILL } else { Signal::TERM };
    let raw = Pid::from_raw(pid.get()).ok_or_else(|| anyhow::anyhow!("Invalid PID: {pid}"))?;
    kill_process(raw, signal)?;

    Ok(())
}

pub(crate) fn create(hypervisor_type: HypervisorType) -> Backend {
    match hypervisor_type {
        HypervisorType::Firecracker => Backend::Firecracker(FirecrackerDriver::new()),
        HypervisorType::CloudHypervisor => Backend::CloudHypervisor(CloudHypervisorDriver::new()),
        HypervisorType::Qemu | HypervisorType::Unspecified => Backend::Qemu(QemuDriver::new()),
    }
}
