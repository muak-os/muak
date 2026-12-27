//! Rendering and error classification of the resolved install plan.

use std::io::Result as IoResult;

use anyhow::Error as AnyhowError;
use api::error::{ApiError, Code};
use api::provision::disks::Info as DiskInfo;
use api::provision::install::{Plan, PlannedPartition};
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

use crate::commands::Failure;

const DISK_COLUMNS: [&str; 7] = ["ROLE", "DEVICE", "SIZE", "SERIAL", "WWID", "MODEL", "WIPE"];
const PARTITION_COLUMNS: [&str; 4] = ["DISK", "ROLE", "NAME", "SIZE"];

/// Prints the resolved disks, the data that will be destroyed and the partitions.
pub(crate) fn print(plan: &Plan, console: &Console) -> IoResult<()> {
    console.table(&table(&DISK_COLUMNS, disk_rows(plan)))?;

    if plan.wipe {
        for device in wiped(plan) {
            console.line(
                Role::ErrorText,
                &format!("Wiping {device} destroys every partition on it"),
            )?;
        }
    }

    console.table(&table(&PARTITION_COLUMNS, partition_rows(plan)))
}

/// Returns the device path of the system disk, for operator messages.
pub(crate) fn system_path(plan: &Plan) -> &str {
    system_disk(plan).map_or("unknown disk", |disk| &disk.path)
}

/// Maps install plan API errors to command failures and exit codes.
pub(super) fn classify(error: ApiError) -> AnyhowError {
    match error.code() {
        Code::FailedPrecondition => {
            Failure::preflight(format!("Install preflight failed: {}", error.message())).into()
        }
        Code::InvalidRequest => Failure::usage(error.message().to_owned()).into(),
        Code::Unauthenticated
        | Code::PermissionDenied
        | Code::NotFound
        | Code::MethodNotAllowed
        | Code::AlreadyExists
        | Code::Conflict
        | Code::NotInstalled
        | Code::RequestTooLarge
        | Code::UnsupportedMediaType
        | Code::Unimplemented
        | Code::Unavailable
        | Code::Timeout
        | Code::Internal => AnyhowError::new(error),
    }
}

const fn system_disk(plan: &Plan) -> Option<&DiskInfo> {
    plan.system_disk.as_ref()
}

fn table(headers: &[&str], rows: Vec<Vec<String>>) -> Table {
    let mut table = Table::new().header(headers);

    for row in rows {
        table = table.row(&row);
    }

    table
}

fn disk_rows(plan: &Plan) -> Vec<Vec<String>> {
    vec![disk_row(system_disk(plan), "system", plan)]
}

fn disk_row(disk: Option<&DiskInfo>, role: &str, plan: &Plan) -> Vec<String> {
    let Some(disk) = disk else {
        return vec![
            role.to_owned(),
            "not in inventory".to_owned(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            yes_no(plan.wipe),
        ];
    };

    vec![
        role.to_owned(),
        disk.path.clone(),
        tui::units::bytes(disk.size_bytes),
        disk.serial.clone(),
        disk.wwid.clone(),
        disk.model.clone(),
        yes_no(plan.wipe),
    ]
}

fn wiped(plan: &Plan) -> Vec<&str> {
    plan.system_disk
        .iter()
        .map(|disk| disk.path.as_str())
        .collect()
}

fn partition_rows(plan: &Plan) -> Vec<Vec<String>> {
    plan.partitions.iter().map(partition_row).collect()
}

fn partition_row(partition: &PlannedPartition) -> Vec<String> {
    vec![
        partition.disk.clone(),
        partition.role.clone(),
        partition.name.clone(),
        partition_size(partition),
    ]
}

fn partition_size(partition: &PlannedPartition) -> String {
    if partition.fill {
        "remaining".to_owned()
    } else {
        tui::units::bytes(partition.size_bytes)
    }
}

fn yes_no(value: bool) -> String {
    if value {
        "yes".to_owned()
    } else {
        "no".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str) -> DiskInfo {
        DiskInfo {
            name: name.to_owned(),
            path: format!("/dev/{name}"),
            size_bytes: 2048,
            model: "Disk".to_owned(),
            removable: false,
            read_only: false,
            partitions: Vec::new(),
            serial: "SN123".to_owned(),
            wwid: "naa.5000".to_owned(),
            bus_path: String::new(),
            subsystem: String::new(),
            rotational: false,
            cdrom: false,
            symlinks: Vec::new(),
            is_system: true,
        }
    }

    fn plan() -> Plan {
        Plan {
            system_disk: Some(disk("sda")),
            wipe: true,
            partitions: vec![PlannedPartition {
                disk: "/dev/sda".to_owned(),
                role: "EFI".to_owned(),
                name: "EFI".to_owned(),
                size_bytes: 1024,
                fill: false,
            }],
        }
    }

    #[test]
    fn the_system_disk_is_listed() {
        // ARRANGE
        let plan = plan();

        // ACT
        let rows = disk_rows(&plan);

        // ASSERT
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0][0], "system");
        assert_eq!(rows[0][1], "/dev/sda");
    }

    #[test]
    fn wiped_devices_hold_the_system_disk() {
        // ARRANGE
        let plan = plan();

        // ACT
        let devices = wiped(&plan);

        // ASSERT
        assert_eq!(devices, ["/dev/sda"]);
    }

    #[test]
    fn missing_disks_render_as_not_in_inventory() {
        // ARRANGE
        let mut plan = plan();
        plan.system_disk = None;

        // ACT
        let rows = disk_rows(&plan);

        // ASSERT
        assert_eq!(rows[0][1], "not in inventory");
    }

    #[test]
    fn fixed_partitions_show_their_byte_size() {
        // ARRANGE
        let plan = plan();
        let partition = plan.partitions.first().expect("planned partition");

        // ACT
        let row = partition_row(partition);

        // ASSERT
        assert_eq!(row[3], "1 KiB");
    }

    #[test]
    fn fill_partitions_show_the_remaining_space() {
        // ARRANGE
        let plan = plan();
        let mut partition = plan.partitions[0].clone();

        // ACT
        partition.fill = true;
        let row = partition_row(&partition);

        // ASSERT
        assert_eq!(row[3], "remaining");
    }

    #[test]
    fn system_path_is_the_system_device() {
        // ARRANGE
        let plan = plan();

        // ACT
        let path = system_path(&plan);

        // ASSERT
        assert_eq!(path, "/dev/sda");
    }

    #[test]
    fn classify_maps_preflight_usage_and_other_errors() {
        // ARRANGE
        let preflight = classify(ApiError::failed_precondition("Use --allow-system-disk"));
        let usage = classify(ApiError::invalid_request("bad config"));
        let other = classify(ApiError::internal("boom"));

        // ACT / ASSERT
        assert_eq!(
            preflight.downcast_ref::<Failure>().map(Failure::code),
            Some(3_i32)
        );
        assert!(preflight.to_string().contains("Install preflight failed"));
        assert_eq!(
            usage.downcast_ref::<Failure>().map(Failure::code),
            Some(2_i32)
        );
        assert!(other.downcast_ref::<ApiError>().is_some());
    }
}
