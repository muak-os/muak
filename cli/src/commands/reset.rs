use core::time::Duration;

use anyhow::{Context as _, Result};
use api::error::Code;
use api::provision::disks::{Info as DiskInfo, Partition as PartitionInfo};
use api_http::client::provision;
use config::user::ClientConfig;
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

use crate::client::connection::Connection;
use crate::commands::{consent, disks};

const CONFIRM_PHRASE: &str = "FACTORY RESET";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);
const PLAN_COLUMNS: [&str; 4] = ["PARTITION", "ROLE", "SIZE", "MOUNT"];
const REMOVABLE_ROLES: [&str; 2] = ["STATE", "EPHEMERAL"];

struct Plan<'a> {
    installed: bool,
    context_name: Option<&'a str>,
    rows: Vec<[String; 4]>,
}

impl Plan<'_> {
    fn table(&self) -> Table {
        let table = Table::new().header(&PLAN_COLUMNS);

        self.rows.iter().fold(table, |table, row| table.row(row))
    }

    fn context_message(&self) -> Option<String> {
        self.context_name
            .map(|name| format!("Context '{name}' would be removed"))
    }
}

/// Handles the reset command.
///
/// # Errors
///
/// Returns an error when the reset request fails or output cannot be written.
pub async fn handle(
    connection: &mut Connection,
    dry_run: bool,
    yes: bool,
    context_name: Option<String>,
    console: &Console,
) -> Result<()> {
    console.line(Role::Error, "WARNING: This will perform a factory reset!")?;
    console.line(
        Role::ErrorText,
        "All data, VMs, and configuration will be permanently deleted.",
    )?;
    console.line(
        Role::ErrorText,
        "The system will reboot into maintenance mode.\n",
    )?;

    if dry_run {
        let installed = config_installed(connection).await?;
        let disks = disks::fetch(connection).await?;

        return print_plan(&plan(&disks, installed, context_name.as_deref()), console);
    }

    consent::require(CONFIRM_PHRASE, yes)?;

    let steps = console.steps()?;

    steps.start("Initiating factory reset...");

    let reset_result = async {
        let client = connection.connect().await?;

        provision::reset(client, REQUEST_TIMEOUT)
            .await
            .map_err(anyhow::Error::from)
    }
    .await;

    if let Err(error) = reset_result {
        steps.fail("Factory reset failed");
        let _finish_result = steps.finish();

        return Err(error).context("Failed to send factory reset request");
    }

    steps.complete("Factory reset initiated");

    if let Some(ctx_name) = context_name
        && let Ok(mut config) = ClientConfig::load()
        && config.remove_context(&ctx_name).is_ok()
        && config.save().is_ok()
    {
        let msg = format!("Removed context '{ctx_name}'");
        steps.complete(&msg);
    }

    steps.start("Rebooting into maintenance mode...");
    steps.finish()?;

    Ok(())
}

/// Reports whether the server has an installed config.
///
/// # Errors
///
/// Returns an error when the config request fails for reasons other than not installed.
pub async fn config_installed(connection: &mut Connection) -> Result<bool> {
    let client = connection.connect().await?;
    match provision::config(client, REQUEST_TIMEOUT).await {
        Ok(_document) => Ok(true),
        Err(error) if error.code() == Code::NotInstalled => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn plan<'a>(disks: &[DiskInfo], installed: bool, context_name: Option<&'a str>) -> Plan<'a> {
    Plan {
        installed,
        context_name,
        rows: plan_rows(disks),
    }
}

fn plan_rows(disks: &[DiskInfo]) -> Vec<[String; 4]> {
    disks
        .iter()
        .flat_map(|disk| disk.partitions.iter())
        .filter(|part| REMOVABLE_ROLES.contains(&part.gpt_name.as_str()))
        .map(plan_row)
        .collect()
}

fn plan_row(part: &PartitionInfo) -> [String; 4] {
    [
        part.path.clone(),
        part.gpt_name.clone(),
        tui::units::bytes(part.size_bytes),
        disks::text(&part.mount_point),
    ]
}

fn print_plan(plan: &Plan<'_>, console: &Console) -> Result<()> {
    if !plan.installed {
        console.line(Role::Warn, "System is not installed yet")?;
    }

    if plan.rows.is_empty() {
        console.line(Role::Warn, "No STATE or EPHEMERAL partitions found")?;
    } else {
        console.info("Dry run: a factory reset would remove:")?;
        console.table(&plan.table())?;
    }

    if let Some(message) = plan.context_message() {
        console.info(&message)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use tui::screen::ansi::Ansi;
    use tui::size::Size;
    use tui::style::Theme;

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn partition(name: &str, gpt_name: &str, mount_point: &str) -> PartitionInfo {
        PartitionInfo {
            number: 1,
            start_sector: 2048,
            size_bytes: GIB,
            name: name.to_owned(),
            path: format!("/dev/{name}"),
            fstype: "ext4".to_owned(),
            gpt_name: gpt_name.to_owned(),
            mount_point: mount_point.to_owned(),
            in_use: true,
        }
    }

    fn disk(name: &str, partitions: Vec<PartitionInfo>) -> DiskInfo {
        DiskInfo {
            name: name.to_owned(),
            path: format!("/dev/{name}"),
            size_bytes: GIB,
            model: "Model".to_owned(),
            removable: false,
            read_only: false,
            partitions,
            serial: "Serial".to_owned(),
            wwid: "Wwid".to_owned(),
            bus_path: String::new(),
            subsystem: String::new(),
            rotational: true,
            cdrom: false,
            symlinks: Vec::new(),
            is_system: true,
        }
    }

    fn render(table: &Table) -> String {
        let mut screen = Ansi::new(Vec::new(), Size::default());
        table.render(&mut screen, Theme::plain()).unwrap();

        String::from_utf8(screen.into_inner()).unwrap()
    }

    #[test]
    fn reset_timeout_is_ten_minutes() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(600));
    }

    #[test]
    fn plan_lists_the_removable_partitions_of_an_installed_system() {
        // ARRANGE
        let disks = vec![disk(
            "sda",
            vec![
                partition("sda1", "EFI", "/boot"),
                partition("sda2", "STATE", "/run/muak"),
                partition("sda3", "EPHEMERAL", ""),
            ],
        )];

        // ACT
        let plan = plan(&disks, true, None);

        // ASSERT
        assert!(plan.installed);
        assert_eq!(plan.rows.len(), 2);
        assert_eq!(plan.rows[0][0], "/dev/sda2");
        assert_eq!(plan.rows[0][1], "STATE");
        assert_eq!(plan.rows[0][2], tui::units::bytes(GIB));
        assert_eq!(plan.rows[0][3], "/run/muak");
        assert_eq!(plan.rows[1][0], "/dev/sda3");
        assert_eq!(plan.rows[1][1], "EPHEMERAL");
        assert_eq!(plan.rows[1][3], "-");
    }

    #[test]
    fn plan_reports_an_uninstalled_system() {
        // ARRANGE
        let disks = Vec::new();

        // ACT
        let plan = plan(&disks, false, None);

        // ASSERT
        assert!(!plan.installed);
        assert_eq!(plan.rows.len(), 0);
        assert!(plan.context_message().is_none());
    }

    #[test]
    fn plan_reports_the_context_that_would_be_removed() {
        // ARRANGE
        let disks = vec![disk("sda", vec![partition("sda2", "STATE", "")])];

        // ACT
        let plan = plan(&disks, true, Some("edge"));

        // ASSERT
        assert_eq!(
            plan.context_message().as_deref(),
            Some("Context 'edge' would be removed")
        );
        assert_eq!(plan.rows.len(), 1);
    }

    #[test]
    fn plan_ignores_disks_without_removable_partitions() {
        // ARRANGE
        let disks = vec![
            disk("sda", vec![partition("sda1", "EFI", "/boot")]),
            disk("sdb", vec![partition("sdb1", "", "")]),
        ];

        // ACT
        let plan = plan(&disks, true, None);

        // ASSERT
        assert_eq!(plan.rows.len(), 0);
    }

    #[test]
    fn plan_table_renders_the_header_and_one_line_per_removable_partition() {
        // ARRANGE
        let disks = vec![disk(
            "sda",
            vec![
                partition("sda1", "EFI", "/boot"),
                partition("sda2", "STATE", "/run/muak"),
                partition("sda3", "EPHEMERAL", ""),
            ],
        )];
        let plan = plan(&disks, true, None);

        // ACT
        let output = render(&plan.table());

        // ASSERT
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("PARTITION"));
        assert!(lines[0].contains("ROLE"));
        assert!(lines[0].contains("SIZE"));
        assert!(lines[0].contains("MOUNT"));
        assert!(lines[1].starts_with("/dev/sda2"));
        assert!(lines[2].starts_with("/dev/sda3"));
    }
}
