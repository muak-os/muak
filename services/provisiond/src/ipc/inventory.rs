//! Conversion of the disk inventory into its API representation.

use api::provision::disks::{Info, Partition};
use blockdev::model::{Disk, Partition as DiskPartition};

use crate::disk::roles;

/// Converts a discovered disk into its API representation.
pub(crate) fn to_disk_info(disk: &Disk) -> Info {
    Info {
        is_system: roles::is_system(disk),
        cdrom: false,
        symlinks: Vec::new(),
        name: disk.name().to_owned(),
        path: disk.path().to_string_lossy().into_owned(),
        size_bytes: disk.size_bytes(),
        model: disk.model().to_owned(),
        removable: disk.removable(),
        read_only: disk.read_only(),
        serial: disk.serial().unwrap_or_default().to_owned(),
        wwid: disk.wwid().unwrap_or_default().to_owned(),
        bus_path: disk.bus_path().unwrap_or_default().to_owned(),
        subsystem: disk.subsystem().unwrap_or_default().to_owned(),
        rotational: disk.rotational(),
        partitions: disk.partitions().iter().map(to_partition_info).collect(),
    }
}

/// Converts a discovered partition into its API representation.
pub(crate) fn to_partition_info(partition: &DiskPartition) -> Partition {
    Partition {
        in_use: roles::in_use(partition),
        number: partition.number(),
        start_sector: partition.start_sector(),
        size_bytes: partition.size_bytes(),
        name: partition.name().to_owned(),
        path: partition.path().to_string_lossy().into_owned(),
        fstype: partition.fstype().unwrap_or_default().to_owned(),
        gpt_name: partition.gpt_name().unwrap_or_default().to_owned(),
        mount_point: partition.mount_point().unwrap_or_default().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ::disk::role::Role;

    use super::*;

    #[test]
    fn to_disk_info_maps_the_inventory_fields() {
        // ARRANGE
        let disk = Disk::new(
            "sda".to_owned(),
            PathBuf::from("/dev/sda"),
            4096,
            "Disk".to_owned(),
        )
        .with_serial(Some("SN123".to_owned()))
        .with_wwid(Some("naa.5000".to_owned()))
        .with_bus_path(Some("/pci0000:00/sda".to_owned()))
        .with_subsystem(Some("scsi".to_owned()))
        .with_rotational(true)
        .with_read_only(true)
        .with_partitions(vec![
            DiskPartition::new(1, 2048, 1024, "sda1".to_owned(), PathBuf::from("/dev/sda1"))
                .with_fstype(Some("ext4".to_owned()))
                .with_gpt_name(Some(Role::State.gpt_name().to_owned()))
                .with_mount_point(Some("/mnt".to_owned())),
        ]);

        // ACT
        let info = to_disk_info(&disk);

        // ASSERT
        assert_eq!(info.serial, "SN123");
        assert_eq!(info.wwid, "naa.5000");
        assert_eq!(info.bus_path, "/pci0000:00/sda");
        assert_eq!(info.subsystem, "scsi");
        assert!(info.rotational);
        assert!(!info.cdrom, "cdrom is a constant of the mapping");
        assert!(info.symlinks.is_empty(), "symlinks are always empty");
        assert!(info.is_system);

        let partition = info.partitions.first().expect("partition");
        assert_eq!(partition.gpt_name, Role::State.gpt_name());
        assert_eq!(partition.mount_point, "/mnt");
        assert!(partition.in_use);
    }

    #[test]
    fn absent_optional_facts_map_to_empty_strings_at_the_boundary() {
        // ARRANGE
        let disk = Disk::new(
            "sda".to_owned(),
            PathBuf::from("/dev/sda"),
            4096,
            "Model".to_owned(),
        )
        .with_partitions(vec![DiskPartition::new(
            1,
            2048,
            1024,
            "sda1".to_owned(),
            PathBuf::from("/dev/sda1"),
        )]);

        // ACT
        let info = to_disk_info(&disk);

        // ASSERT
        assert_eq!(info.serial, "");
        assert_eq!(info.wwid, "");
        assert_eq!(info.bus_path, "");
        assert_eq!(info.subsystem, "");
        let partition = info.partitions.first().expect("partition");
        assert_eq!(partition.fstype, "");
        assert_eq!(partition.gpt_name, "");
        assert_eq!(partition.mount_point, "");
    }
}
