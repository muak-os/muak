pub mod auth;
pub mod config;
mod consent;
pub mod context;
pub mod disks;
pub mod dmesg;
mod failure;
pub mod install;
mod legacy;
pub mod logs;
mod offline;
pub mod power;
pub mod reset;
pub mod rollback;
pub mod security;
pub mod service;
pub mod update;
pub mod version;
pub mod vm;

use anyhow::Result;
use api_http::client::Client;
pub(crate) use failure::Failure;
use tui::console::Console;

use crate::client::connection;
use crate::commands::vm::Action as VmAction;
use crate::{Cli, Commands};

/// Routes CLI commands to their handlers.
pub(crate) async fn run(cli: Cli, console: &Console) -> Result<()> {
    if offline::handle(&cli, console).await? {
        return Ok(());
    }

    let timeout_secs = if matches!(
        &cli.command,
        Commands::Install { .. } | Commands::Update { .. } | Commands::Reset { .. }
    ) {
        600
    } else if matches!(
        &cli.command,
        Commands::Vm {
            action: VmAction::Create { .. },
        }
    ) {
        3600
    } else if matches!(
        &cli.command,
        Commands::Logs { follow: true, .. } | Commands::Dmesg { follow: true }
    ) {
        86400
    } else {
        30
    };
    let skip_preflight = cli.skip_version_check || matches!(cli.command, Commands::Version);
    if uses_http(&cli.command) {
        let (client, _endpoint, _context_name) =
            connection::resolve_http(&cli, skip_preflight, console).await?;

        return handle_http_cmd(cli, client, console).await;
    }

    let (channel, endpoint, context_name) =
        connection::resolve(&cli, timeout_secs, skip_preflight, console).await?;

    legacy::handle(cli, channel, endpoint, context_name, console).await
}

const fn uses_http(command: &Commands) -> bool {
    matches!(
        command,
        Commands::Logs { .. } | Commands::Dmesg { .. } | Commands::Service { .. }
    )
}

async fn handle_http_cmd(cli: Cli, mut client: Client, console: &Console) -> Result<()> {
    match cli.command {
        Commands::Logs {
            service,
            tail,
            follow,
            level,
        } => logs::handle(&mut client, service, tail, follow, level, console).await,
        Commands::Dmesg { follow } => dmesg::handle(&mut client, follow, console).await,
        Commands::Service { action, name } => {
            service::handle(&mut client, service::action(action, name), console).await
        }
        Commands::Auth { .. }
        | Commands::Security { .. }
        | Commands::Vm { .. }
        | Commands::Config { .. }
        | Commands::Rollback { .. }
        | Commands::Context { .. }
        | Commands::Install { .. }
        | Commands::Update { .. }
        | Commands::Reset { .. }
        | Commands::Reboot
        | Commands::Shutdown { .. }
        | Commands::Disks { .. }
        | Commands::Version => anyhow::bail!("Command not handled"),
    }
}
