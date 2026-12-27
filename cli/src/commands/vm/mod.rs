//! Virtual machine management commands.

pub mod create;
pub mod lifecycle;
pub mod list;
pub mod logs;
mod spec;

use core::time::Duration;

use anyhow::Result;
use clap::Subcommand;
use tui::console::Console;

use self::create::VmSpec;
use crate::client::connection::Connection;

pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Subcommand)]
pub enum Action {
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        cmdline: Option<String>,
        #[arg(long)]
        kernel: Option<String>,
        #[arg(long)]
        initrd: Option<String>,
        vmm: String,
        #[arg(long, default_value = "1")]
        cpus: u32,
        #[arg(long, default_value = "512")]
        memory: u64,
        #[arg(long)]
        disk: Vec<String>,
        #[arg(long, default_value = "1024")]
        disk_size: u64,
    },
    Start {
        vm_id: String,
    },
    Stop {
        vm_id: String,
        #[arg(long)]
        force: bool,
    },
    Delete {
        vm_id: String,
    },
    Logs {
        vm_id: String,
        #[arg(long, short = 'n', default_value = "0")]
        tail: i64,
    },
    List,
}

/// Routes VM subcommands to their handlers.
pub(crate) async fn handle(
    connection: &mut Connection,
    action: Action,
    console: &Console,
) -> Result<()> {
    match action {
        Action::Create {
            name,
            cmdline,
            kernel,
            initrd,
            vmm,
            cpus,
            memory,
            disk,
            disk_size,
        } => {
            create::handle(
                connection,
                VmSpec {
                    name,
                    cmdline,
                    kernel,
                    initrd,
                    vmm,
                    cpus,
                    memory,
                    disk,
                    disk_size,
                },
                console,
            )
            .await
        }
        Action::Start { vm_id } => lifecycle::handle_start(connection, vm_id, console).await,
        Action::Stop { vm_id, force } => {
            lifecycle::handle_stop(connection, vm_id, force, console).await
        }
        Action::Delete { vm_id } => lifecycle::handle_delete(connection, vm_id, console).await,
        Action::Logs { vm_id, tail } => logs::handle(connection, vm_id, tail, console).await,
        Action::List => list::handle(connection, console).await,
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::REQUEST_TIMEOUT;

    #[test]
    fn default_vm_request_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }
}
