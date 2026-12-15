//! btrfs formatting, mounting, quota, and teardown for Muak volumes.

use core::time::Duration;
use std::fs::OpenOptions;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use disk::role::Role;
use rustix::fs::{AtFlags, CWD, Mode, mkdir, sync, unlinkat};
use rustix::io::Errno;
use rustix::mount::{MountFlags, UnmountFlags, mount as sys_mount, unmount as sys_unmount};

use crate::error::{Result, VolumeError, attempt, describe};
use crate::luks;

// Number of polls spent waiting for a device node to appear.
const DEVICE_POLLS: u32 = 30;

// Delay between two device node polls.
const DEVICE_POLL_DELAY: Duration = Duration::from_millis(100);

/// Runtime mount point of `role`, absent when the role is not mounted at runtime.
#[must_use = "callers must handle a role that is never mounted"]
pub const fn mount_point(role: Role) -> Option<&'static str> {
    match role {
        Role::State => Some("/run/state"),
        Role::Ephemeral => Some("/run/ephemeral"),
        Role::Esp => None,
    }
}

/// Formats `device` as btrfs with the GPT name of `role` as its label.
///
/// # Errors
///
/// Returns [`VolumeError::NotEncrypted`] for the ESP, and
/// [`VolumeError::FormatBtrfs`] when the device cannot be opened or formatted.
pub fn format(role: Role, device: &str) -> Result<()> {
    luks::require_encrypted(role)?;

    kmsg::info!(
        "Formatting {} as btrfs with label '{}'",
        device,
        role.gpt_name()
    );

    wait_for_device(device)?;

    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(device)
        .map_err(|source| VolumeError::FormatBtrfs {
            role,
            source: btrfs::error::BtrfsError::Io(source),
        })?;

    let device_size = blockdev::device::size(&file).map_err(|source| VolumeError::FormatBtrfs {
        role,
        source: btrfs::error::BtrfsError::Blockdev(source),
    })?;

    let config = btrfs::FormatConfig {
        label: role.gpt_name(),
        fsid: new_uuid(),
        chunk_uuid: new_uuid(),
        dev_uuid: new_uuid(),
        fs_uuid: new_uuid(),
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };

    btrfs::format_with(&mut file, device_size, &config)
        .map_err(|source| VolumeError::FormatBtrfs { role, source })?;

    kmsg::info!("btrfs formatting complete");

    Ok(())
}

/// Mounts the mapping of `role` at its runtime mount point.
///
/// # Errors
///
/// Returns [`VolumeError::NotMountable`] when the role has no runtime mount
/// point, and the [`VolumeError`] of the mapping or mount step otherwise.
pub fn mount(role: Role) -> Result<()> {
    let target = require_mount_point(role)?;
    let device = luks::mapper_path(role)?;

    wait_for_device(&device)?;

    mount_mapped(role, &device, target)
}

/// Unmounts the runtime mount point of `role`, treating an absent mount as success.
///
/// # Errors
///
/// Returns [`VolumeError::NotMountable`] when the role has no runtime mount
/// point, and [`VolumeError::Unmount`] when the unmount fails.
pub fn unmount(role: Role) -> Result<()> {
    let target = require_mount_point(role)?;

    kmsg::info!("Unmounting {}", target);

    unmount_path(target).map_err(|source| VolumeError::Unmount {
        mount_point: target.to_owned(),
        source,
    })?;

    kmsg::info!("Unmounted {}", target);

    Ok(())
}

/// Unmounts the runtime mount point of `role`, logging a warning instead of failing.
pub fn try_unmount(role: Role) {
    if let Err(error) = unmount(role) {
        kmsg::warn!("Failed to unmount {:?}: {}", role, describe(&error));
    }
}

/// Unmounts and closes `role`, removing its runtime mount point.
///
/// # Errors
///
/// Returns [`VolumeError::NotMountable`] when the role has no runtime mount
/// point, and the first teardown failure after attempting every step.
pub fn teardown(role: Role) -> Result<()> {
    let target = require_mount_point(role)?;

    let unmounted = unmount(role);
    let closed = luks::close(role);

    remove_mount_point(target);

    attempt(unmounted, closed)
}

/// Tears down the EPHEMERAL then the STATE volume, attempting both.
///
/// # Errors
///
/// Returns the first teardown failure after attempting every volume.
pub fn teardown_all() -> Result<()> {
    attempt(teardown(Role::Ephemeral), teardown(Role::State))
}

/// Enables the btrfs quota on the runtime mount point of `role`.
///
/// # Errors
///
/// Returns [`VolumeError::NotMountable`] when the role has no runtime mount
/// point, and [`VolumeError::Quota`] when the quota cannot be enabled.
pub fn enable_quota(role: Role) -> Result<()> {
    let target = require_mount_point(role)?;

    btrfs::quota::enable(target).map_err(|source| VolumeError::Quota {
        mount_point: target.to_owned(),
        source,
    })
}

fn require_mount_point(role: Role) -> Result<&'static str> {
    mount_point(role).ok_or(VolumeError::NotMountable { role })
}

fn new_uuid() -> [u8; 16] {
    *uuid::Uuid::new_v4().as_bytes()
}

fn mount_mapped(role: Role, device: &str, target: &str) -> Result<()> {
    // `mount` already waited for the node, so this only guards the node
    // disappearing between the wait and the mount.
    if !Path::new(device).exists() {
        return Err(VolumeError::MissingDevice {
            device: device.to_owned(),
        });
    }

    unmount_path(target).map_err(|source| VolumeError::Unmount {
        mount_point: target.to_owned(),
        source,
    })?;
    create_mount_point(target)?;

    sys_mount(device, target, "btrfs", MountFlags::empty(), None).map_err(|source| {
        VolumeError::Mount {
            role,
            mount_point: target.to_owned(),
            source: source.into(),
        }
    })
}

fn unmount_path(target: &str) -> core::result::Result<(), std::io::Error> {
    sync();

    match sys_unmount(target, UnmountFlags::empty()) {
        Ok(()) | Err(Errno::NOENT | Errno::INVAL) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn create_mount_point(target: &str) -> Result<()> {
    match mkdir(target, Mode::RWXU | Mode::RWXG | Mode::ROTH) {
        Ok(()) | Err(Errno::EXIST) => Ok(()),
        Err(source) => Err(VolumeError::MountPoint {
            path: target.to_owned(),
            source: source.into(),
        }),
    }
}

fn remove_mount_point(target: &str) {
    if let Err(error) = unlinkat(CWD, target, AtFlags::REMOVEDIR)
        && error != Errno::NOENT
    {
        kmsg::warn!("Failed to remove {}: {}", target, error);
    }
}

fn wait_for_device(device: &str) -> Result<()> {
    for _ in 0..DEVICE_POLLS {
        if Path::new(device).exists() {
            return Ok(());
        }
        std::thread::sleep(DEVICE_POLL_DELAY);
    }

    Err(VolumeError::DeviceTimeout {
        device: device.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Device path that never exists on a test host.
    const MISSING_DEVICE: &str = "/dev/mapper/nonexistent-volume";

    #[test]
    fn mount_points_map_the_encrypted_roles() {
        // ARRANGE
        let roles = [Role::State, Role::Ephemeral, Role::Esp];

        // ACT
        let points = roles.map(mount_point);

        // ASSERT
        assert_eq!(
            points,
            [Some("/run/state"), Some("/run/ephemeral"), None],
            "the ESP has no runtime mount point"
        );
    }

    #[test]
    fn mount_mapped_rejects_a_missing_device() {
        // ARRANGE
        let target = "/run/nonexistent-volume";

        // ACT
        let result = mount_mapped(Role::Ephemeral, MISSING_DEVICE, target);

        // ASSERT
        assert!(matches!(
            result,
            Err(VolumeError::MissingDevice { device }) if device == MISSING_DEVICE
        ));
    }

    #[test]
    fn unmount_path_treats_an_absent_mount_as_success() {
        // ARRANGE
        let target = "/run/nonexistent-volume";

        // ACT
        let result = unmount_path(target);

        // ASSERT
        assert!(result.is_ok(), "an absent mount must be a no-op");
    }

    #[test]
    fn mount_operations_reject_the_esp() {
        // ARRANGE
        let device = MISSING_DEVICE;

        // ACT
        let results = (
            format(Role::Esp, device),
            mount(Role::Esp),
            unmount(Role::Esp),
            enable_quota(Role::Esp),
            teardown(Role::Esp),
        );

        // ASSERT
        assert!(
            matches!(
                results.0,
                Err(VolumeError::NotEncrypted { role: Role::Esp })
            ),
            "formatting the ESP is not an encrypted volume operation"
        );
        assert!(
            matches!(
                results.1,
                Err(VolumeError::NotMountable { role: Role::Esp })
            ),
            "the ESP has no runtime mount point"
        );
        assert!(
            matches!(
                results.2,
                Err(VolumeError::NotMountable { role: Role::Esp })
            ),
            "the ESP has no runtime mount point"
        );
        assert!(
            matches!(
                results.3,
                Err(VolumeError::NotMountable { role: Role::Esp })
            ),
            "the ESP has no runtime mount point"
        );
        assert!(
            matches!(
                results.4,
                Err(VolumeError::NotMountable { role: Role::Esp })
            ),
            "the ESP has no runtime mount point"
        );
    }
}
