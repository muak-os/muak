use core::time::Duration;

use anyhow::{Context as _, Result};
use api::error::Code;
use api::provision::config::Document;
use api::provision::disks::{Info as DiskInfo, Partition as PartitionInfo};
use api::route::Method;
use api_http::client::Client;
use config::user::ClientConfig;
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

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
pub(crate) async fn handle(
    client: &mut Client,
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
        let installed = config_installed(client).await?;
        let disks = disks::fetch(client).await?;

        return print_plan(&plan(&disks, installed, context_name.as_deref()), console);
    }

    consent::require(CONFIRM_PHRASE, yes)?;

    let steps = console.steps()?;

    steps.start("Initiating factory reset...");

    let request = api_http::client::empty_request(Method::Post, "/v1/reset")?;

    if let Err(error) = client.call_empty(request, REQUEST_TIMEOUT).await {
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

async fn config_installed(client: &mut Client) -> Result<bool> {
    let request = api_http::client::empty_request(Method::Get, "/v1/config")?;

    match client.call::<Document>(request, REQUEST_TIMEOUT).await {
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
    use core::future::Ready;

    use api::error::ApiError;
    use api::provision::config::Document;
    use api::provision::disks::List;
    use api_http::body::Body;
    use config::user::ServerContext;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;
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

    fn reset_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/config") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &Document {
                    config: "host = {}".to_owned(),
                },
            )),
            ("GET", "/v1/disks") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &List {
                    disks: vec![disk("sda", vec![partition("sda2", "STATE", "")])],
                },
            )),
            ("POST", "/v1/reset") => core::future::ready(Ok(api_http::json::no_content())),
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    fn uninstalled_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/config") => {
                core::future::ready(Err(ApiError::not_installed("not installed")))
            }
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    #[tokio::test]
    async fn dry_run_detects_installed_from_config_response() {
        // ARRANGE
        let installed_server = MockHttpServer::start(reset_handler).expect("start mock server");
        let mut installed_client = installed_server
            .connect()
            .await
            .expect("connect mock server");
        let missing_server = MockHttpServer::start(uninstalled_handler).expect("start mock server");
        let mut missing_client = missing_server.connect().await.expect("connect mock server");

        // ACT
        let installed = config_installed(&mut installed_client).await;
        let missing = config_installed(&mut missing_client).await;

        // ASSERT
        assert!(installed.expect("installed"));
        assert!(!missing.expect("missing"));
        installed_server.shutdown().await;
        missing_server.shutdown().await;
    }

    #[tokio::test]
    async fn reset_dry_run_and_actual_reset_use_http_endpoints() {
        // ARRANGE
        let server = MockHttpServer::start(reset_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let dry_run = handle(&mut client, true, true, None, &console).await;
        let actual = handle(&mut client, false, true, None, &console).await;

        // ASSERT
        dry_run.expect("dry run should succeed");
        actual.expect("reset should succeed");
        server.shutdown().await;
    }

    fn reset_failure_handler(
        request: Request<Incoming>,
    ) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("POST", "/v1/reset") => core::future::ready(Err(ApiError::internal("reset failed"))),
            (_, _) => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    #[tokio::test]
    async fn reset_failure_returns_a_contextualized_error() {
        // ARRANGE
        let server = MockHttpServer::start(reset_failure_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, false, true, None, &console)
            .await
            .expect_err("reset failure must error");

        // ASSERT
        assert!(
            error
                .to_string()
                .contains("Failed to send factory reset request")
        );
        assert_eq!(
            error
                .chain()
                .find_map(|cause| cause.downcast_ref::<ApiError>())
                .map(ApiError::code),
            Some(Code::Internal)
        );
        server.shutdown().await;
    }

    #[tokio::test]
    async fn successful_reset_removes_the_requested_context() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("config.toml");
        let path_text = path.to_str().expect("config path").to_owned();
        // SAFETY: nextest runs each test in its own process.
        unsafe {
            std::env::set_var("MUAK_CONFIG", &path_text);
        }
        let mut config = ClientConfig::default();
        config.add_context(
            "edge",
            ServerContext {
                endpoint: "edge:50051".to_owned(),
                ca: None,
                crt: None,
                key: None,
            },
        );
        config.save().expect("save config");
        let server = MockHttpServer::start(reset_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, false, true, Some("edge".to_owned()), &console).await;

        // ASSERT
        result.expect("reset should succeed");
        let loaded = ClientConfig::load().expect("reload config");
        assert!(loaded.get_context("edge").is_none());
        // SAFETY: nextest runs each test in its own process.
        unsafe {
            std::env::remove_var("MUAK_CONFIG");
        }
        server.shutdown().await;
    }
}
