//! Mount table reading and mount/unmount helpers.

use anyhow::{Context as _, Result, bail};
use blockdev::device;
use blockdev::kernel::Kernel;
use blockdev::mounts::Mount;
use rustix::fs::sync;
use rustix::io::Errno;
use rustix::mount::{MountFlags, UnmountFlags, mount, unmount as sys_unmount};

use super::target::Targets;

/// Retrieves all partitions mounted from the specified disk.
///
/// The kernel view is supplied by the caller.
pub(crate) fn get_disk_mounts<K: Kernel>(kernel: &K, disk: &str) -> Vec<Mount> {
    of_disk(kernel.mounts(), disk)
}

/// Unmounts all partitions in the provided list, deepest mount points first.
pub(crate) fn unmount_all(partitions: &[Mount]) -> Result<()> {
    let mut sorted: Vec<_> = partitions.iter().collect();
    sorted.sort_by_key(|mount| core::cmp::Reverse(mount.mount_point.len()));

    for mount in sorted {
        sys_unmount(mount.mount_point.as_str(), UnmountFlags::empty()).with_context(|| {
            format!(
                "Failed to unmount {} from {}",
                mount.device, mount.mount_point
            )
        })?;
    }

    Ok(())
}

/// Mounts the EFI System Partition at `mount_point`.
pub(crate) fn efi(device: &str, mount_point: &str) -> Result<()> {
    kmsg::info!("Mounting EFI partition {} at {}", device, mount_point);

    std::fs::create_dir_all(mount_point)
        .with_context(|| format!("Failed to create mount point {mount_point}"))?;

    mount(device, mount_point, "vfat", MountFlags::NOATIME, None)
        .with_context(|| format!("Failed to mount EFI partition {device} at {mount_point}"))
}

/// Unmounts `mount_point`, logging a warning instead of returning an error.
pub(crate) fn try_unmount(mount_point: &str) {
    if let Err(error) = unmount(mount_point) {
        kmsg::warn!("Failed to unmount {}: {}", mount_point, error);
    }
}

/// Unmounts `mount_point`, treating an absent mount as success.
pub(crate) fn unmount(mount_point: &str) -> Result<()> {
    kmsg::info!("Unmounting {}", mount_point);
    sync();

    match sys_unmount(mount_point, UnmountFlags::empty()) {
        Ok(()) => {
            kmsg::info!("Unmounted {}", mount_point);
            Ok(())
        }
        Err(Errno::NOENT | Errno::INVAL) => {
            kmsg::warn!("{} not mounted, skipping", mount_point);
            Ok(())
        }
        Err(error) => bail!("Failed to unmount {mount_point}: {error}"),
    }
}

/// Unmounts every filesystem on the targets so partitioning can proceed.
pub(crate) fn unmount_targets(targets: &Targets) -> Result<()> {
    let kernel = blockdev::handle();
    let device = targets.system.as_str();
    let mounted = get_disk_mounts(&kernel, device);
    if mounted.is_empty() {
        return Ok(());
    }

    sync();

    unmount_all(&mounted).with_context(|| format!("Failed to unmount '{device}'"))
}

fn of_disk(mut mounts: Vec<Mount>, disk: &str) -> Vec<Mount> {
    mounts.retain(|mount| device::belongs_to(&mount.device, disk));

    mounts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_disk_keeps_the_disk_and_its_own_partitions() {
        // ARRANGE
        let mounts = vec![
            Mount {
                device: "/dev/sda".to_owned(),
                mount_point: "/".to_owned(),
            },
            Mount {
                device: "/dev/sda1".to_owned(),
                mount_point: "/boot".to_owned(),
            },
            Mount {
                device: "/dev/sdaa1".to_owned(),
                mount_point: "/mnt/other".to_owned(),
            },
        ];

        // ACT
        let selected = of_disk(mounts, "/dev/sda");

        // ASSERT
        let devices: Vec<&str> = selected.iter().map(|mount| mount.device.as_str()).collect();
        assert_eq!(devices, ["/dev/sda", "/dev/sda1"]);
    }

    #[test]
    fn unmounting_an_absent_mount_succeeds() {
        // ARRANGE
        let mount_point = "/run/nonexistent-mount";

        // ACT
        let result = unmount(mount_point);

        // ASSERT
        assert!(result.is_ok(), "an absent mount must unmount successfully");
    }
}
