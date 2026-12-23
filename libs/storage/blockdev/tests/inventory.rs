//! Integration tests for the sysfs disk inventory.

pub mod common;

#[cfg(test)]
mod tests {
    use std::os::unix::fs::FileExt as _;
    use std::path::Path;

    use blockdev::error::BlockdevError;
    use blockdev::kernel::Kernel as _;
    use blockdev::linux::Linux;
    use blockdev::types::Disk;

    use crate::common::Fixture;

    const LUKS_MAGIC: [u8; 6] = *b"LUKS\xba\xbe";
    const BTRFS_MAGIC_OFFSET: u64 = 0x10040;
    const BTRFS_MAGIC: [u8; 8] = *b"_BHRfS_M";

    fn write_magic(device: &Path, offset: u64, magic: &[u8]) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(device)
            .expect("device node");
        let end = offset
            .checked_add(u64::try_from(magic.len()).expect("magic length"))
            .expect("magic offset");
        file.set_len(end).expect("device size");
        file.write_all_at(magic, offset).expect("magic");
    }

    #[test]
    fn lists_the_physical_disks_sorted_by_name() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sdb", 2048);
        fixture.disk("sda", 2048);
        fixture.disk("sdz", 0);
        for ignored in ["loop0", "dm-0", "ram0", "sr0"] {
            fixture.disk(ignored, 2048);
        }

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");

        // ASSERT
        let names: Vec<&str> = disks.iter().map(Disk::name).collect();
        assert_eq!(names, ["sda", "sdb"], "pseudo devices and empty disks");
    }

    #[test]
    fn reads_the_disk_facts() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 4096);
        fixture.attribute("sda", "removable", "1\n");
        fixture.attribute("sda", "ro", "1\n");
        fixture.attribute("sda", "queue/rotational", "1\n");
        fixture.attribute("sda", "device/model", "Samsung SSD\n");
        fixture.attribute("sda", "device/serial", "SN123\n");
        fixture.attribute("sda", "wwid", "naa.5000\n");

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");
        let disk: &Disk = disks.first().expect("disk");

        // ASSERT
        let expected_path = fixture.roots().dev.join("sda");
        assert_eq!(disk.path(), expected_path.as_path());
        assert_eq!(disk.size_bytes(), 4096 * gpt::plan::SECTOR_SIZE);
        assert_eq!(disk.model(), "Samsung SSD");
        assert_eq!(disk.serial(), Some("SN123"));
        assert_eq!(disk.wwid(), Some("naa.5000"));
        assert_eq!(disk.subsystem(), Some("scsi"));
        assert!(disk.rotational(), "rotational media");
        assert!(disk.removable(), "removable media");
        assert!(disk.read_only(), "read only media");
    }

    #[test]
    fn falls_back_to_the_disk_name_for_a_blank_or_missing_model() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 4096);
        fixture.disk("sdb", 4096);
        fixture.attribute("sda", "device/model", " \t\n");
        std::fs::remove_file(fixture.roots().block.join("sdb/device/model")).expect("remove model");

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");

        // ASSERT
        let models: Vec<(&str, &str)> = disks
            .iter()
            .map(|disk| (disk.name(), disk.model()))
            .collect();
        assert_eq!(
            models,
            [("sda", "sda"), ("sdb", "sdb")],
            "blank and missing models fall back to the disk name"
        );
    }

    #[test]
    fn reports_no_bus_path_when_the_device_target_is_missing() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 4096);
        std::fs::remove_dir_all(fixture.roots().block.join("sda/device")).expect("remove device");

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");
        let disk: &Disk = disks.first().expect("disk");

        // ASSERT
        assert_eq!(disk.bus_path(), None);
    }

    #[test]
    fn reads_absent_facts_as_none_and_falls_back_to_the_disk_name_for_the_model() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 4096);
        let sysfs = fixture.roots().block.join("sda");
        std::fs::remove_file(sysfs.join("device/model")).expect("remove model");
        std::fs::remove_file(sysfs.join("device/subsystem")).expect("remove link");

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");
        let disk: &Disk = disks.first().expect("disk");

        // ASSERT
        assert_eq!(
            disk.model(),
            "sda",
            "a missing model falls back to the name"
        );
        assert_eq!(disk.serial(), None);
        assert_eq!(disk.wwid(), None);
        assert_eq!(disk.subsystem(), None);
    }

    #[test]
    fn discovers_the_partitions_of_a_disk() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 8192);
        fixture.partition("sda", "sda2", 2, "BULK", 4096, 2048);
        fixture.partition("sda", "sda1", 1, "STATE", 2048, 1024);
        let state = fixture.roots().dev.join("sda1");
        fixture.mounts(&format!(
            "{} /run/state ext4 rw,relatime 0 0\n",
            state.to_string_lossy()
        ));

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");
        let partitions = disks.first().expect("disk").partitions();

        // ASSERT
        assert_eq!(partitions.len(), 2);
        let first = partitions.first().expect("first partition");
        assert_eq!(first.number(), 1, "partitions are sorted by number");
        assert_eq!(first.start_sector(), 2048);
        assert_eq!(first.size_bytes(), 1024 * gpt::plan::SECTOR_SIZE);
        assert_eq!(first.name(), "sda1");
        assert_eq!(first.path(), state.as_path());
        assert_eq!(first.gpt_name(), Some("STATE"));
        assert_eq!(first.mount_point(), Some("/run/state"));
        assert_eq!(first.fstype(), None);
        let second = partitions.get(1).expect("second partition");
        assert_eq!(second.number(), 2, "partitions are sorted by number");
        assert_eq!(second.mount_point(), None);
    }

    #[test]
    fn reads_an_empty_partname_as_no_gpt_name() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 8192);
        fixture.partition("sda", "sda1", 1, "", 2048, 1024);

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");
        let gpt_name = disks
            .first()
            .expect("disk")
            .partitions()
            .first()
            .expect("partition")
            .gpt_name();

        // ASSERT
        assert_eq!(gpt_name, None);
    }

    #[test]
    fn detects_an_ext4_filesystem_on_a_partition() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 8192);
        fixture.partition("sda", "sda1", 1, "STATE", 2048, 1024);
        let device = fixture.roots().dev.join("sda1");
        write_magic(&device, 0x438, &[0x53, 0xEF]);

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");
        let fstype = disks
            .first()
            .expect("disk")
            .partitions()
            .first()
            .expect("partition")
            .fstype();

        // ASSERT
        assert_eq!(fstype, Some("ext4"));
    }

    #[test]
    fn reports_the_filesystem_inside_a_luks_mapping() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 8192);
        fixture.partition("sda", "sda1", 1, "STATE", 2048, 1024);
        write_magic(&fixture.roots().dev.join("sda1"), 0, &LUKS_MAGIC);
        fixture.holder("sda/sda1", "dm-0");
        fixture.mapping("dm-0", "state");
        let mapped = fixture.mapped_node("state");
        write_magic(&mapped, BTRFS_MAGIC_OFFSET, &BTRFS_MAGIC);

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");
        let fstype = disks
            .first()
            .expect("disk")
            .partitions()
            .first()
            .expect("partition")
            .fstype();

        // ASSERT
        assert_eq!(fstype, Some("btrfs"));
    }

    #[test]
    fn reports_an_unmapped_luks_partition_as_encrypted() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 8192);
        fixture.partition("sda", "sda1", 1, "STATE", 2048, 1024);
        write_magic(&fixture.roots().dev.join("sda1"), 0, &LUKS_MAGIC);

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");
        let fstype = disks
            .first()
            .expect("disk")
            .partitions()
            .first()
            .expect("partition")
            .fstype();

        // ASSERT
        assert_eq!(fstype, Some("crypto_LUKS"));
    }

    #[test]
    fn skips_a_disk_with_an_unparsable_attribute() {
        // ARRANGE
        let fixture = Fixture::new();
        fixture.disk("sda", 2048);
        fixture.disk("sdb", 2048);
        fixture.attribute("sdb", "size", "not-a-number\n");

        // ACT
        let disks = Linux::rooted(&fixture.roots()).disks().expect("disks");

        // ASSERT
        let names: Vec<&str> = disks.iter().map(Disk::name).collect();
        assert_eq!(names, ["sda"], "an unreadable disk is skipped");
    }

    #[test]
    fn a_missing_block_root_is_an_error() {
        // ARRANGE
        let fixture = Fixture::new();
        let mut roots = fixture.roots();
        roots.block = roots.block.join("missing");

        // ACT
        let error = Linux::rooted(&roots).disks().unwrap_err();

        // ASSERT
        assert!(
            matches!(error, BlockdevError::MissingRoot(_)),
            "a missing sysfs must be reported, got {error}"
        );
    }
}
