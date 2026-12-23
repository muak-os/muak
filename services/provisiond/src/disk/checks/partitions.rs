//! Partition safety checks shared by the install and wipe paths.

use blockdev::model::Disk;

use crate::check::Check;
use crate::disk::roles;

pub(crate) fn read_only(disk: &Disk) -> Check {
    if disk.read_only() {
        return Check::fail(
            "read_only",
            format!(
                "Disk '{}' is read-only and cannot be wiped",
                disk.path().display()
            ),
        );
    }

    Check::pass(
        "read_only",
        format!("'{}' is writable", disk.path().display()),
    )
}

pub(crate) fn mounted(disk: &Disk, allow: bool) -> Check {
    let mounted = disk
        .partitions()
        .iter()
        .find_map(|partition| partition.mount_point());

    match mounted {
        Some(mount_point) if !allow => Check::fail(
            "mounted_partitions",
            format!(
                "Disk '{}' is mounted at '{mount_point}', unmount it or pass --force / --allow-system-disk to override",
                disk.path().display()
            ),
        ),
        Some(_) => Check::pass(
            "mounted_partitions",
            format!(
                "'{}' is mounted and will be unmounted",
                disk.path().display()
            ),
        ),
        None => Check::pass(
            "mounted_partitions",
            format!("'{}' has no mounted partitions", disk.path().display()),
        ),
    }
}

pub(crate) fn muak(disk: &Disk, allow: bool) -> Check {
    if !roles::is_system(disk) {
        return Check::pass(
            "muak_partitions",
            format!("'{}' has no Muak STATE partition", disk.path().display()),
        );
    }

    if allow {
        return Check::pass(
            "muak_partitions",
            format!(
                "'{}' carries the Muak STATE partition and the override was given",
                disk.path().display()
            ),
        );
    }

    Check::fail(
        "muak_partitions",
        format!(
            "Disk '{}' carries the Muak STATE partition, pass --force / --allow-system-disk to overwrite it",
            disk.path().display()
        ),
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ::disk::role::Role;
    use blockdev::model::Partition;
    use tempfile::NamedTempFile;

    use super::super::for_disk;
    use super::*;
    use crate::disk::constants::MIN_DISK_SIZE;

    fn disk(path: &str) -> Disk {
        Disk::new(
            path.rsplit('/').next().unwrap_or_default().to_owned(),
            PathBuf::from(path),
            MIN_DISK_SIZE,
            "Model".to_owned(),
        )
    }

    fn partition(number: u32, mount_point: Option<&str>, gpt_name: Option<&str>) -> Partition {
        Partition::new(
            number,
            0,
            0,
            format!("sda{number}"),
            PathBuf::from(format!("/dev/sda{number}")),
        )
        .with_gpt_name(gpt_name.map(str::to_owned))
        .with_mount_point(mount_point.map(str::to_owned))
    }

    fn install(disk: &Disk, name: &str) -> bool {
        for_disk(disk, false)
            .into_iter()
            .find(|check| check.name == name)
            .expect("install check")
            .passed
    }

    #[test]
    fn read_only_refuses_a_read_only_disk() {
        // ARRANGE
        let disk = disk("/dev/sda").with_read_only(true);

        // ACT
        let check = read_only(&disk);

        // ASSERT
        assert!(!check.passed);
    }

    #[test]
    fn a_mounted_partition_fails_the_install_list_and_the_wipe_check() {
        // ARRANGE
        let file = NamedTempFile::new().expect("temp disk");
        let disk = disk(file.path().to_str().expect("utf8")).with_partitions(vec![partition(
            1,
            Some("/mnt/data"),
            None,
        )]);

        // ACT
        let install_passed = install(&disk, "mounted_partitions");
        let wipe = mounted(&disk, false);

        // ASSERT
        assert!(!install_passed, "the install list must refuse the mount");
        assert!(!wipe.passed, "the wipe check must refuse the mount");
        assert!(mounted(&disk, true).passed, "the override must pass");
    }

    #[test]
    fn state_partitions_fail_the_muak_check_on_both_paths() {
        // ARRANGE
        let state_file = NamedTempFile::new().expect("state disk");
        let state = disk(state_file.path().to_str().expect("utf8"))
            .with_partitions(vec![partition(1, None, Some(Role::State.gpt_name()))]);

        // ACT
        let state_install = install(&state, "muak_partitions");
        let state_wipe = muak(&state, false);

        // ASSERT
        assert!(!state_install, "the install list must refuse STATE");
        assert!(!state_wipe.passed, "the wipe check must refuse STATE");
    }

    #[test]
    fn a_disk_without_muak_partitions_passes_both_paths() {
        // ARRANGE
        let file = NamedTempFile::new().expect("temp disk");
        let disk = disk(file.path().to_str().expect("utf8"));

        // ACT
        let install_passed = install(&disk, "muak_partitions");
        let wipe = muak(&disk, false);

        // ASSERT
        assert!(install_passed, "the install list must accept the disk");
        assert!(wipe.passed, "the wipe check must accept the disk");
        assert!(for_disk(&disk, false).iter().all(|check| check.passed));
    }
}
