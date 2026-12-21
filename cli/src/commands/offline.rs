use ::config::user::ClientConfig;
use anyhow::Result;
use tui::console::Console;
use tui::style::Role;

use crate::commands::config::Action as ConfigAction;
use crate::commands::{auth, context, update};
use crate::{Cli, Commands};

pub(super) async fn handle(cli: &Cli, console: &Console) -> Result<bool> {
    match cli.command {
        Commands::Config {
            action: ConfigAction::Generate,
        } if !cli.insecure => {
            console.write(&::config::system::serialize_default())?;

            Ok(true)
        }
        Commands::Context { ref action } => {
            context::handle(action, console)?;

            Ok(true)
        }
        Commands::Auth { action: None } => {
            let endpoint = cli.endpoint.as_ref().ok_or_else(|| {
                anyhow::anyhow!(
                    "Missing --endpoint. Use 'muakctl auth --endpoint <ip>:<port> --insecure' to authenticate."
                )
            })?;
            if !cli.insecure {
                anyhow::bail!(
                    "Authentication enrollment requires --insecure. Use 'muakctl auth --endpoint <ip>:<port> --insecure'."
                );
            }
            auth::enroll::enroll(endpoint, console).await?;

            Ok(true)
        }
        Commands::Update {
            ref version,
            ref config,
            ..
        } => {
            update::ensure_target(version.as_deref(), config.as_deref())?;

            Ok(false)
        }
        Commands::Install {
            force: false,
            dry_run: false,
            ..
        } if has_existing_credentials(cli)? => {
            console.line(
                Role::Warn,
                "Existing credentials found for this server. Remove the context to reinstall.",
            )?;

            Ok(true)
        }
        Commands::Config { .. }
        | Commands::Auth { action: Some(_) }
        | Commands::Install { .. }
        | Commands::Security { .. }
        | Commands::Vm { .. }
        | Commands::Rollback { .. }
        | Commands::Service { .. }
        | Commands::Disks { .. }
        | Commands::Dmesg { .. }
        | Commands::Logs { .. }
        | Commands::Reset { .. }
        | Commands::Apply { .. }
        | Commands::Get { .. }
        | Commands::Watch { .. }
        | Commands::Describe { .. }
        | Commands::Delete { .. }
        | Commands::Reboot
        | Commands::Shutdown { .. }
        | Commands::Version => Ok(false),
    }
}

fn has_existing_credentials(cli: &Cli) -> Result<bool> {
    if !cli.insecure {
        return Ok(false);
    }
    let Some(endpoint) = cli.endpoint.as_ref() else {
        return Ok(false);
    };
    let config = ClientConfig::load()?;

    Ok(config.has_credentials_for_endpoint(endpoint))
}
