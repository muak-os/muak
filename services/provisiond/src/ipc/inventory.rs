//! Conversion of the disk inventory into its protobuf representation.

use blockdev::types;

use super::proto::provision::{DiskInfo, PartitionInfo};
use crate::disk::roles;

/// Converts a discovered disk into its protobuf representation.
///
/// Optional attributes become empty strings because the protobuf wire schema
/// carries plain strings; the CLI treats an empty string as absent.
pub(crate) fn to_disk_info(disk: &types::Disk) -> DiskInfo {
    DiskInfo {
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

/// Converts a discovered partition into its protobuf representation.
///
/// Optional attributes become empty strings because the protobuf wire schema
/// carries plain strings; the CLI treats an empty string as absent.
pub(crate) fn to_partition_info(partition: &types::Partition) -> PartitionInfo {
    PartitionInfo {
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
        let disk = types::Disk::new(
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
            types::Partition::new(1, 2048, 1024, "sda1".to_owned(), PathBuf::from("/dev/sda1"))
                .with_fstype(Some("ext4".to_owned()))
                .with_gpt_name(Some(Role::State.gpt_name().to_owned()))
                .with_mount_point(Some("/mnt".to_owned())),
        ]);

        // ACT
        let proto = to_disk_info(&disk);

        // ASSERT
        assert_eq!(proto.serial, "SN123");
        assert_eq!(proto.wwid, "naa.5000");
        assert_eq!(proto.bus_path, "/pci0000:00/sda");
        assert_eq!(proto.subsystem, "scsi");
        assert!(proto.rotational);
        assert!(!proto.cdrom, "cdrom is a constant of the proto mapping");
        assert!(proto.symlinks.is_empty(), "symlinks are always empty");
        assert!(proto.is_system);

        let partition = proto.partitions.first().expect("partition");
        assert_eq!(partition.gpt_name, Role::State.gpt_name());
        assert_eq!(partition.mount_point, "/mnt");
        assert!(partition.in_use);
    }

    #[test]
    fn absent_optional_facts_map_to_empty_strings_at_the_proto_boundary() {
        // ARRANGE
        let disk = types::Disk::new(
            "sda".to_owned(),
            PathBuf::from("/dev/sda"),
            4096,
            "Model".to_owned(),
        )
        .with_partitions(vec![types::Partition::new(
            1,
            2048,
            1024,
            "sda1".to_owned(),
            PathBuf::from("/dev/sda1"),
        )]);

        // ACT
        let proto = to_disk_info(&disk);

        // ASSERT
        assert_eq!(proto.serial, "");
        assert_eq!(proto.wwid, "");
        assert_eq!(proto.bus_path, "");
        assert_eq!(proto.subsystem, "");
        let partition = proto.partitions.first().expect("partition");
        assert_eq!(partition.fstype, "");
        assert_eq!(partition.gpt_name, "");
        assert_eq!(partition.mount_point, "");
    }
}
