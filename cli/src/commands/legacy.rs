use ::config::user::ClientConfig;
use anyhow::Result;
use tonic::transport::Channel;
use tui::console::Console;

use crate::client::provision_service::provision_service_client::ProvisionServiceClient;
use crate::client::security_service::security_service_client::SecurityServiceClient;
use crate::client::vm_service::vm_service_client::VmServiceClient;
use crate::commands::install::Options;
use crate::commands::{
    auth, config, disks, install, power, reset, rollback, security, update, version, vm,
};
use crate::{Cli, Commands};

pub(super) async fn handle(
    cli: Cli,
    channel: Channel,
    endpoint: String,
    context: Option<String>,
    console: &Console,
) -> Result<()> {
    match cli.command {
        Commands::Auth { action } => {
            let action =
                action.ok_or_else(|| anyhow::anyhow!("Auth action missing in online handler"))?;

            auth::handle(channel, action, console).await
        }
        Commands::Config { action } => config::handle(channel, action, console).await,
        Commands::Rollback { action } => rollback::handle(channel, action, console).await,
        Commands::Security { action } => {
            let mut client = SecurityServiceClient::new(channel);

            security::handle(&mut client, action, console).await
        }
        Commands::Vm { action } => {
            let mut client = VmServiceClient::new(channel);

            vm::handle(&mut client, action, console).await
        }
        Commands::Install {
            force,
            config,
            dry_run,
            allow_system_disk,
        } => {
            let mut client = ProvisionServiceClient::new(channel);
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
            let ctx_name = context.as_ref().ok_or_else(|| {
                anyhow::anyhow!(
                    "'update' requires an installed system and cannot be used in maintenance mode!"
                )
            })?;
            let config = ClientConfig::load()?;
            let mut ctx = config
                .get_context(ctx_name)
                .ok_or_else(|| anyhow::anyhow!("Context '{ctx_name}' not found."))?
                .clone();
            ctx.endpoint = endpoint;

            update::handle(&ctx, version, config_path, force, offline, console).await
        }
        Commands::Disks { action, wide } => {
            let mut client = ProvisionServiceClient::new(channel);

            disks::handle(&mut client, action, wide, console).await
        }
        Commands::Reset { dry_run, yes } => {
            let mut client = ProvisionServiceClient::new(channel);

            reset::handle(&mut client, dry_run, yes, context, console).await
        }
        Commands::Reboot => {
            let mut client = ProvisionServiceClient::new(channel);

            power::reboot(&mut client, console).await
        }
        Commands::Shutdown { yes } => {
            let mut client = ProvisionServiceClient::new(channel);

            power::shutdown(&mut client, console, yes).await
        }
        Commands::Version => version::handle(channel, console).await,
        Commands::Service { .. }
        | Commands::Dmesg { .. }
        | Commands::Logs { .. }
        | Commands::Context { .. } => anyhow::bail!("Command not handled"),
    }
}
