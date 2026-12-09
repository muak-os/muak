//! Generic executor that materializes a declarative plan onto a physical disk.

use std::fs::{File, OpenOptions};

use ::disk::document;
use ::disk::plan::{Plan, Size};
use ::disk::role::Role;
use anyhow::{Context as _, Result, anyhow, bail};
use blockdev::device;
use partdev::{clear, kernel};
use parttable::gpt::layout::{Placement, PlacementRequest, Size as PlacementSize, Start};
use parttable::gpt::partition::Partition as GptPartition;
use parttable::gpt::table::{ENTRIES_BYTES, Table, last_usable_lba_for};

use super::constants::SECTOR_SIZE;
use super::format::wait_for_device;
use super::gpt::{uuid_now, verify};

/// Deterministic disk GUID used so provisioned disks share a stable identifier.
const DISK_GUID: [u8; 16] = [0xff; 16];

/// One partition of an applied plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppliedPartition {
    /// Functional role; `None` for foreign partitions kept by the platform.
    pub(crate) role: Option<Role>,
    /// GPT partition name.
    pub(crate) name: String,
    /// GPT partition type GUID (hyphenated UUID string).
    pub(crate) type_guid: String,
    /// Placed size in bytes.
    pub(crate) size_bytes: u64,
    /// Resolved device path (e.g. `/dev/nvme0n1p1`).
    pub(crate) device: String,
}

/// Result of applying a plan to a disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppliedPlan {
    /// All applied partitions, preserved ones first, in placement order.
    pub(crate) partitions: Vec<AppliedPartition>,
}

impl AppliedPlan {
    /// Returns the applied partition with the given role.
    ///
    /// # Errors
    ///
    /// Returns an error when no applied partition carries the role.
    pub(crate) fn role(&self, role: Role) -> Result<&AppliedPartition> {
        self.partitions
            .iter()
            .find(|partition| partition.role == Some(role))
            .ok_or_else(|| anyhow!("plan for role '{role:?}' was not applied"))
    }
}

/// Applies a partition plan to `disk` and registers the partitions in the kernel.
///
/// # Errors
///
/// Returns an error when the plan cannot be materialized or devices fail to appear.
pub(crate) fn plan(disk: &str, plan: &Plan) -> Result<AppliedPlan> {
    kmsg::info!(
        "Applying partition plan to {} ({} partitions, wipe={})",
        disk,
        plan.partitions.len(),
        plan.wipe
    );

    if plan.wipe {
        kmsg::info!("Wiping existing partition table on {}", disk);
        kernel::rescan(disk)?;
        clear::fast(disk)?;
    }

    let file = open_disk_rw(disk)?;
    let device_size = partdev::table::device_size(&file)?;
    let mut entries = [0_u8; ENTRIES_BYTES];
    let mut gpt = load_table(&file, device_size, plan.wipe, &mut entries)?;

    let created = place_all(&mut gpt, plan)?;

    partdev::table::commit(&file, &gpt, device_size)?;
    drop(file);

    kmsg::info!("Re-reading partition table of {}", disk);
    kernel::rescan(disk)?;
    verify(disk);

    let mut applied = Vec::new();

    for (placement, role) in created {
        let path = device::partition_path(disk, placement.number);
        wait_for_device(&path)?;
        applied.push(AppliedPartition {
            role,
            name: placement.partition.name.to_string(),
            type_guid: document::guid(&placement.partition.type_guid),
            size_bytes: partition_bytes(&placement.partition, gpt.sector_size()),
            device: path,
        });
    }

    kmsg::info!("Partition plan applied on {}", disk);

    Ok(AppliedPlan {
        partitions: applied,
    })
}

/// Loads the table to place into, creating an empty one when `wipe` is set.
///
/// `device_size` is the size of the device in bytes. A wiped disk gets a
/// 512-byte-sector table because `blockdev` exposes no logical sector size, so a
/// device already formatted for 4096-byte sectors is only preserved without a wipe.
///
/// # Errors
///
/// Returns an error when the table is unreadable or larger than the device.
pub(crate) fn load_table<'a>(
    file: &File,
    device_size: u64,
    wipe: bool,
    entries: &'a mut [u8; ENTRIES_BYTES],
) -> Result<Table<'a>> {
    if wipe {
        return Ok(Table::create(
            entries,
            device_size.checked_div(SECTOR_SIZE).unwrap_or(0),
            SECTOR_SIZE,
            DISK_GUID,
        )?);
    }

    let table = partdev::table::read(file, entries).map_err(|error| {
        anyhow!("no partition table found; cannot append to a blank disk: {error}")
    })?;

    if table
        .partitions()
        .any(|(_, partition)| partition.name == Role::State.gpt_name())
    {
        bail!("disk already holds a Muak STATE partition; wipe it before applying a plan");
    }

    let sectors = device_size.checked_div(table.sector_size()).unwrap_or(0);
    if table.last_usable_lba() > last_usable_lba_for(sectors, table.sector_size())? {
        bail!(
            "partition table claims usable LBA {} but the device only has {} sectors",
            table.last_usable_lba(),
            sectors
        );
    }

    Ok(table)
}

/// Places every plan partition into `gpt`, returning the resolved placements.
///
/// # Errors
///
/// Returns an error when a partition cannot be placed or does not fit.
pub(crate) fn place_all(
    gpt: &mut Table<'_>,
    plan: &Plan,
) -> Result<Vec<(Placement, Option<Role>)>> {
    let mut created = Vec::new();

    for spec in &plan.partitions {
        let request = PlacementRequest::new(
            spec.type_guid,
            *uuid::Uuid::new_v7(uuid_now()).as_bytes(),
            &spec.name,
            placement_size(spec.size),
        )
        .start(Start::AfterLastUsed);
        let placement = request
            .place(gpt, gpt.sector_size())
            .with_context(|| format!("cannot place partition '{}'", spec.name))?;
        created.push((placement, spec.role));
    }

    Ok(created)
}

/// Resolved size of a placed partition in bytes for `sector_size` byte sectors,
/// or zero when the LBAs overflow.
pub(crate) fn partition_bytes(partition: &GptPartition, sector_size: u64) -> u64 {
    partition
        .ending_lba
        .checked_sub(partition.starting_lba)
        .and_then(|spans| spans.checked_add(1))
        .and_then(|lbas| lbas.checked_mul(sector_size))
        .unwrap_or(0)
}

const fn placement_size(size: Size) -> PlacementSize {
    match size {
        Size::Fixed(bytes) => PlacementSize::Bytes(bytes),
        Size::Fill => PlacementSize::FillToLastUsable,
    }
}

fn open_disk_rw(disk: &str) -> Result<File> {
    Ok(OpenOptions::new().read(true).write(true).open(disk)?)
}

#[cfg(test)]
mod tests {
    use ::disk::plan::PartitionSpec;
    use parttable::gpt::name::Name;
    use parttable::gpt::partition::{LINUX_FS_GUID, Partition};
    use tempfile::NamedTempFile;

    use super::*;

    // Creates a disk image of `sector_count` sectors holding a GPT with `names`.
    fn disk_with_table(sector_count: u64, names: &[&str]) -> NamedTempFile {
        let disk = NamedTempFile::new().expect("temp file");
        disk.as_file()
            .set_len(sector_count.saturating_mul(SECTOR_SIZE))
            .expect("resize");
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table =
            Table::create(&mut entries, sector_count, SECTOR_SIZE, DISK_GUID).expect("table");

        for (index, name) in names.iter().enumerate() {
            let offset = u64::try_from(index).unwrap_or(0);
            let starting_lba = 2048_u64.saturating_add(offset.saturating_mul(4096));
            table.set_partition(
                u32::try_from(offset.saturating_add(1)).unwrap_or(0),
                &Partition {
                    type_guid: LINUX_FS_GUID,
                    unique_guid: [u8::try_from(offset).unwrap_or(0); 16],
                    starting_lba,
                    ending_lba: starting_lba.saturating_add(4095),
                    attributes: 0,
                    name: Name::new(name).expect("name"),
                },
            );
        }

        let device_size = sector_count.saturating_mul(SECTOR_SIZE);
        partdev::table::commit(disk.as_file(), &table, device_size).expect("commit table");

        disk
    }

    fn open(disk: &NamedTempFile) -> File {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(disk.path())
            .expect("open disk")
    }

    #[test]
    fn place_all_rejects_over_long_partition_name() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut table =
            Table::create(&mut entries, 0x0002_0000, SECTOR_SIZE, DISK_GUID).expect("table");
        let name = "A".repeat(37);
        let plan = Plan::wiped(vec![PartitionSpec::create(
            Role::State,
            &name,
            LINUX_FS_GUID,
            Size::Fixed(1024 * 1024),
        )]);

        // ACT
        let result = place_all(&mut table, &plan);

        // ASSERT
        assert!(result.is_err(), "an over-long name must fail placement");
        assert!(
            !table.has_used_partitions(),
            "a rejected name must not mutate the table"
        );
    }

    #[test]
    fn load_table_rejects_geometry_larger_than_device() {
        // ARRANGE
        let disk = disk_with_table(0x0002_0000, &[]);
        disk.as_file()
            .set_len(32 * 1024 * 1024)
            .expect("truncate disk");
        let file = open(&disk);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let result = load_table(&file, 32 * 1024 * 1024, false, &mut entries);

        // ASSERT
        let error = result.expect_err("a table authored for a larger disk must not be appended to");
        let message = error.to_string();
        assert!(
            message.contains("131038") && message.contains("65536"),
            "the failure must report the table and device geometry, got {message}"
        );
    }

    #[test]
    fn load_table_rejects_already_provisioned_disk() {
        // ARRANGE
        let disk = disk_with_table(0x0002_0000, &[Role::State.gpt_name()]);
        let file = open(&disk);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let result = load_table(
            &file,
            0x0002_0000_u64.saturating_mul(SECTOR_SIZE),
            false,
            &mut entries,
        );

        // ASSERT
        assert!(
            result.is_err(),
            "re-provisioning must not append a second Muak partition set"
        );
    }

    #[test]
    fn load_table_keeps_foreign_partitions() {
        // ARRANGE
        let disk = disk_with_table(0x0002_0000, &["Apple_APFS"]);
        let file = open(&disk);
        let mut entries = [0_u8; ENTRIES_BYTES];

        // ACT
        let table = load_table(
            &file,
            0x0002_0000_u64.saturating_mul(SECTOR_SIZE),
            false,
            &mut entries,
        )
        .expect("foreign table must load");

        // ASSERT
        assert!(
            table.is_partition_used(1),
            "preserved platform partitions must survive"
        );
    }
}
