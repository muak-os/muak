pub mod auth;
pub mod config;
mod consent;
pub mod context;
pub mod disks;
pub mod dmesg;
pub mod failure;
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

use ::config::user::ClientConfig;
use anyhow::Result;
use api_http::client::Client;
pub(crate) use failure::Failure;
use tui::console::Console;

use crate::client::connection::{self, Session};
use crate::commands::install::Options;
use crate::commands::vm::Action as VmAction;
use crate::{Cli, Commands};

/// Routes CLI commands to their handlers.
pub(crate) async fn run(cli: Cli, console: &Console) -> Result<()> {
    if offline::handle(&cli, console).await? {
        return Ok(());
    }

    let timeout_secs = if matches!(
        &cli.command,
        Commands::Vm {
            action: VmAction::Create { .. },
        }
    ) {
        3600
    } else {
        30
    };
    let skip_preflight = cli.skip_version_check || matches!(cli.command, Commands::Version);
    if uses_http(&cli.command) {
        let (client, endpoint, context_name) =
            connection::resolve_http(&cli, skip_preflight, console).await?;

        return handle_http_cmd(cli, client, endpoint, context_name, console).await;
    }

    let (channel, _endpoint, _context_name) =
        connection::resolve(&cli, timeout_secs, skip_preflight, console).await?;

    legacy::handle(cli, channel, console).await
}

const fn uses_http(command: &Commands) -> bool {
    !matches!(command, Commands::Vm { .. })
}

async fn handle_http_cmd(
    cli: Cli,
    mut client: Client,
    endpoint: String,
    context_name: Option<String>,
    console: &Console,
) -> Result<()> {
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
        Commands::Auth { action } => {
            let action = action.ok_or_else(|| anyhow::anyhow!("Auth action missing"))?;

            auth::handle(&mut client, action, console).await
        }
        Commands::Config { action } => config::handle(&mut client, action, console).await,
        Commands::Rollback { action } => rollback::handle(&mut client, action, console).await,
        Commands::Security { action } => security::handle(&mut client, action, console).await,
        Commands::Install {
            force,
            config,
            dry_run,
            allow_system_disk,
        } => {
            let options = Options {
                force,
                config,
                dry_run,
                allow_system_disk,
            };

            install::handle(&mut client, options, &endpoint, console).await
        }
        Commands::Update {
            version,
            config: config_path,
            force,
            offline,
        } => {
            let ctx_name = context_name.ok_or_else(|| {
                anyhow::anyhow!(
                    "'update' requires an installed system and cannot be used in maintenance mode!"
                )
            })?;
            let config = ClientConfig::load()?;
            let mut ctx = config
                .get_context(&ctx_name)
                .ok_or_else(|| anyhow::anyhow!("Context '{ctx_name}' not found."))?
                .clone();
            ctx.endpoint = endpoint;

            update::handle(
                &Session::Context(ctx),
                version,
                config_path,
                force,
                offline,
                console,
            )
            .await
        }
        Commands::Disks { action, wide } => disks::handle(&mut client, action, wide, console).await,
        Commands::Reset { dry_run, yes } => {
            reset::handle(&mut client, dry_run, yes, context_name, console).await
        }
        Commands::Reboot => power::reboot(&mut client, console).await,
        Commands::Shutdown { yes } => power::shutdown(&mut client, console, yes).await,
        Commands::Version => version::handle(&mut client, console).await,
        Commands::Vm { .. } | Commands::Context { .. } => anyhow::bail!("Command not handled"),
    }
}
