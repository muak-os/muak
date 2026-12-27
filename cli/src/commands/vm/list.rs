use anyhow::Result;
use api::route::Method;
use api::vm::{Info, List};
use api_http::client::Client;
use tui::console::Console;
use tui::style::Role;
use tui::table::Table;

use super::REQUEST_TIMEOUT;
use crate::format::{display, time};

/// Lists all VMs.
pub(super) async fn handle(client: &mut Client, console: &Console) -> Result<()> {
    let request = api_http::client::empty_request(Method::Get, "/v1/vms")?;
    let List { vms } = client.call(request, REQUEST_TIMEOUT).await?;

    if vms.is_empty() {
        console.line(Role::Warn, "No VMs")?;

        return Ok(());
    }

    let mut table = Table::new().header(&[
        "VM ID",
        "NAME",
        "STATE",
        "VMM",
        "CPUS",
        "MEMORY(MB)",
        "DISK",
        "PID",
        "CREATED",
    ]);

    for vm in &vms {
        table = vm_row(table, vm);
    }

    console.table(&table)?;

    Ok(())
}

fn vm_row(table: Table, vm: &Info) -> Table {
    let created = time::format_timestamp(vm.created_at);
    let pid_str = pid_text(vm.pid);
    let state_str = display::vm_state_to_string(vm.state);
    let vmm_str = display::hypervisor_to_string(vm.config.hypervisor);
    let cpus = vm.config.cpus;
    let memory_mb = vm.config.memory_mb;
    let disk_str = vm.disk_usage.as_ref().map_or_else(
        || "-".to_owned(),
        |usage| {
            format!(
                "{}/{}",
                tui::units::bytes(usage.used_bytes),
                tui::units::bytes(usage.quota_bytes)
            )
        },
    );
    let cpus_str = cpus.to_string();
    let mem_str = memory_mb.to_string();

    table.row(&[
        vm.vm_id.as_str(),
        vm.name.as_str(),
        state_str,
        vmm_str,
        cpus_str.as_str(),
        mem_str.as_str(),
        disk_str.as_str(),
        pid_str.as_str(),
        created.as_str(),
    ])
}

fn pid_text(pid: i32) -> String {
    if matches!(pid, 0 | -1) {
        "-".to_owned()
    } else {
        pid.to_string()
    }
}

#[cfg(test)]
mod tests {
    use api::error::{ApiError, Code};
    use api::vm::{Config, Disk, DiskUsage, Hypervisor, Info, List, State};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;
    use tui::screen::ansi::Ansi;
    use tui::size::Size;
    use tui::style::Theme;

    use super::*;

    fn sample_info() -> Info {
        Info {
            vm_id: "vm-1".to_owned(),
            name: "vm-one".to_owned(),
            state: State::Running,
            config: Config {
                name: "vm-one".to_owned(),
                cpus: 2,
                memory_mb: 512,
                kernel: "kernel".to_owned(),
                initrd: String::new(),
                cmdline: "console=ttyS0".to_owned(),
                disks: vec![Disk {
                    path: "disk0".to_owned(),
                    readonly: false,
                }],
                hypervisor: Hypervisor::CloudHypervisor,
                root_disk_size_mb: 1024,
            },
            pid: 42,
            created_at: 10,
            started_at: 11,
            tap_device: "tap-1".to_owned(),
            mac_address: "02:00:00:00:00:01".to_owned(),
            disk_usage: Some(DiskUsage {
                used_bytes: 10,
                quota_bytes: 100,
                usage_percent: 10.0,
            }),
        }
    }

    async fn list_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET" || request.uri().path() != "/v1/vms" {
            return Err(ApiError::invalid_request("unexpected request"));
        }

        api_http::json::response(
            StatusCode::OK,
            &List {
                vms: vec![sample_info()],
            },
        )
    }

    async fn empty_list_handler(request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        if request.method().as_str() != "GET" || request.uri().path() != "/v1/vms" {
            return Err(ApiError::invalid_request("unexpected request"));
        }

        api_http::json::response(StatusCode::OK, &List { vms: Vec::new() })
    }

    async fn failing_handler(_request: Request<Incoming>) -> Result<Response<Body>, ApiError> {
        Err(ApiError::internal("backend failure"))
    }

    fn render_row(info: &Info) -> String {
        let table = vm_row(Table::new(), info);
        let mut screen = Ansi::new(Vec::new(), Size::default());
        table
            .render(&mut screen, Theme::plain())
            .expect("render row");

        String::from_utf8(screen.into_inner()).expect("utf8 row")
    }

    #[test]
    fn list_renders_no_pid_sentinel_for_zero_and_negative_one() {
        // ARRANGE
        let cases = [
            (State::Created, 0_i32, "created", "-"),
            (State::Stopped, 0_i32, "stopped", "-"),
            (State::Running, -1_i32, "running", "-"),
            (State::Running, 42_i32, "running", "42"),
        ];

        // ACT
        let rendered: Vec<String> = cases
            .iter()
            .copied()
            .map(|(state, pid, _, _)| {
                let info = Info {
                    state,
                    pid,
                    ..sample_info()
                };

                render_row(&info)
            })
            .collect();

        // ASSERT
        for ((_, _, state_text, pid_text), row) in cases.iter().copied().zip(rendered) {
            assert_eq!(
                row,
                format!(
                    "vm-1  vm-one  {state_text}  cloud-hypervisor  2  512  10 B/100 B  {pid_text}  1970-01-01 00:00:10\n"
                )
            );
        }
    }

    #[tokio::test]
    async fn list_renders_typed_vms() {
        // ARRANGE
        let server = MockHttpServer::start(list_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, &console).await;

        // ASSERT
        result.expect("list should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn list_handles_no_vms() {
        // ARRANGE
        let server = MockHttpServer::start(empty_list_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let result = handle(&mut client, &console).await;

        // ASSERT
        result.expect("empty list should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn list_propagates_api_errors() {
        // ARRANGE
        let server = MockHttpServer::start(failing_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let error = handle(&mut client, &console)
            .await
            .expect_err("backend failure must fail");

        // ASSERT
        let api_error = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ApiError>())
            .expect("context-wrapped API error");
        assert_eq!(api_error.code(), Code::Internal);
        server.shutdown().await;
    }
}
