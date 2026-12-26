//! Kexec-based reboot into the staged update kernel.

extern crate alloc;

use alloc::ffi::CString;
use std::fs::File;
use std::os::fd::AsRawFd as _;
use std::path::Path;

use anyhow::{Context as _, Result};
use rustix::system::RebootCommand;

#[cfg(target_arch = "x86_64")]
const SYS_FILE_LOAD: core::ffi::c_long = 320;

#[cfg(target_arch = "aarch64")]
const SYS_FILE_LOAD: core::ffi::c_long = 294;

#[cfg(target_arch = "riscv64")]
const SYS_FILE_LOAD: core::ffi::c_long = 294;

/// Loads the staged kernel via kexec and reboots into it.
pub(crate) fn run(update_id: &str) -> Result<()> {
    let update_dir = Path::new(super::DIR);
    let kernel_path = update_dir.join("assets").join("kernel");
    let initrd_path = update_dir.join("assets").join("initramfs");

    if let Err(error) = load(&kernel_path, &initrd_path, update_id) {
        let reason = format!("kexec load failed: {error}");
        revert_config(update_id, &super::snapshot::path(), &reason);

        return Err(error).context("Failed to load new kernel with kexec");
    }

    kmsg::info!("kexec booting into update {update_id}");
    if let Err(error) = rustix::system::reboot(RebootCommand::Kexec) {
        let reason = format!("kexec reboot failed: {error}");
        revert_config(update_id, &super::snapshot::path(), &reason);
        return Err(anyhow::anyhow!("Failed to execute new kernel: {error}"));
    }

    Err(anyhow::anyhow!("Kexec reboot returned unexpectedly"))
}

fn revert_config(update_id: &str, snapshot_path: &Path, reason: &str) {
    let failed_version = medium::version().unwrap_or_else(|_| "unknown".to_owned());

    if let Err(revert_error) =
        super::snapshot::restore(update_id, snapshot_path, &failed_version, reason)
    {
        kmsg::error!("Failed to revert config after kexec failure: {revert_error:#}");
    }
}

fn load(kernel_path: &Path, initrd_path: &Path, update_id: &str) -> Result<()> {
    let kernel = File::open(kernel_path).context("Failed to open kernel for kexec")?;
    let initrd = File::open(initrd_path).context("Failed to open initrd for kexec")?;
    let cmdline = add_cmdline_update_marker(update_id)?;

    // SAFETY: kexec_file_load syscall with valid file descriptors and null-terminated string
    let res = unsafe {
        libc::syscall(
            SYS_FILE_LOAD,
            kernel.as_raw_fd(),
            initrd.as_raw_fd(),
            cmdline.as_bytes_with_nul().len(),
            cmdline.as_ptr(),
            0_u64,
        )
    };

    if res != 0 {
        let errno = std::io::Error::last_os_error();
        return Err(anyhow::anyhow!("Failed to load new kernel: {errno}"));
    }

    rustix::fs::sync();

    Ok(())
}

fn add_cmdline_update_marker(update_id: &str) -> Result<CString> {
    let cmdline = std::fs::read_to_string("/proc/cmdline")
        .unwrap_or_default()
        .trim()
        .to_owned();

    let filtered_cmdline = cmdline
        .split_whitespace()
        .filter(|arg| !arg.starts_with("muak.update_id="))
        .collect::<Vec<_>>()
        .join(" ");

    CString::new(format!("{filtered_cmdline} muak.update_id={update_id}"))
        .map_err(|err| anyhow::anyhow!("Kernel cmdline contains interior NUL: {err}"))
}
