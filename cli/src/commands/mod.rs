pub mod auth;
pub mod config;
mod consent;
pub mod context;
pub mod disks;
pub mod dmesg;
mod failure;
pub mod install;
pub mod logs;
pub mod power;
pub mod process;
pub mod reset;
mod resource;
pub mod rollback;
pub mod security;
pub mod service;
pub mod update;
pub mod version;
pub mod vm;

use std::path::PathBuf;

use ::config::user::ClientConfig;
use anyhow::{Result, bail};
pub(crate) use failure::Failure;
use tonic::transport::Channel;
use tui::console::Console;
use tui::style::Role;

use crate::client::log_service::log_service_client::LogServiceClient;
use crate::client::process_service::process_service_client::ProcessServiceClient;
use crate::client::provision_service::provision_service_client::ProvisionServiceClient;
use crate::client::reconcile_service::reconcile_service_client::ReconcileServiceClient;
use crate::client::security_service::security_service_client::SecurityServiceClient;
use crate::client::service_service::service_state_service_client::ServiceStateServiceClient;
use crate::client::version_service::GetVersionRequest;
use crate::client::version_service::version_service_client::VersionServiceClient;
use crate::client::vm_service::vm_service_client::VmServiceClient;
use crate::client::{connect, connect_tls_insecure};
use crate::{Cli, Commands};

/// Resolves the connection based on CLI flags and config.
///
/// Priority:
/// 1. `--insecure` flag: TOFU TLS mode (no cert verification, no client cert).
///    Requires `--endpoint` to specify the server address.
/// 2. `--endpoint` flag (without `--insecure`): use context credentials with
///    the provided endpoint address override.
/// 3. `--context` flag or `MUAK_CONTEXT` env: use specified context.
/// 4. Config default context: use current context from config.
///
/// Returns (`Channel`, `endpoint_address`, `context`).
async fn resolve_connection(
    cli: &Cli,
    timeout_secs: u64,
    skip_preflight: bool,
    console: &Console,
) -> Result<(Channel, String, Option<String>)> {
    if cli.insecure {
        let endpoint = cli.endpoint.as_ref().ok_or_else(|| {
            anyhow::anyhow!("--insecure requires --endpoint to specify the server address.")
        })?;
        let channel = connect_tls_insecure(endpoint, timeout_secs).await?.0;
        if !skip_preflight {
            run_version_preflight(channel.clone(), console).await;
        }
        return Ok((channel, endpoint.clone(), None));
    }

    let config = ClientConfig::load()?;

    let context = cli
        .context
        .as_ref()
        .or(config.context.as_ref())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "No context configured. Run 'muakctl install' or 'muakctl context add' first."
            )
        })?
        .clone();

    let ctx = config.get_context(&context).ok_or_else(|| {
        anyhow::anyhow!(
            "Context '{context}' not found. Run 'muakctl context list' to see available contexts."
        )
    })?;

    let endpoint = cli.endpoint.as_deref().unwrap_or(&ctx.endpoint).to_owned();

    let channel = if cli.endpoint.is_some() {
        let mut ctx_override = ctx.clone();
        ctx_override.endpoint = endpoint.clone();
        connect(&ctx_override, timeout_secs).await?
    } else {
        connect(ctx, timeout_secs).await?
    };

    if !skip_preflight {
        run_version_preflight(channel.clone(), console).await;
    }
    Ok((channel, endpoint, Some(context)))
}

/// Checks CLI vs server version and prints a warning to stderr on mismatch.
async fn run_version_preflight(channel: Channel, console: &Console) {
    let client_ver = env!("CARGO_PKG_VERSION");
    let mut vc = VersionServiceClient::new(channel);
    if let Ok(resp) = vc.get_version(GetVersionRequest {}).await {
        let server_ver = resp.into_inner().version;
        version::print_compat_warning(console, client_ver, &server_ver);
    }
}

/// Routes CLI commands to their handlers.
pub(crate) async fn run(cli: Cli, console: &Console) -> Result<()> {
    if handle_offline_cmd(&cli, console).await? {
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
            action: vm::Action::Create { .. },
        }
    ) {
        3600
    } else if matches!(
        &cli.command,
        Commands::Logs { follow: true, .. }
            | Commands::Dmesg { follow: true }
            | Commands::Watch { .. }
    ) {
        86400
    } else {
        30
    };
    let skip_preflight = cli.skip_version_check || matches!(cli.command, Commands::Version);
    let (channel, endpoint, context_name) =
        resolve_connection(&cli, timeout_secs, skip_preflight, console).await?;

    handle_cmd(cli, channel, endpoint, context_name, console).await
}

/// Handles commands that don't require a server connection.
async fn handle_offline_cmd(cli: &Cli, console: &Console) -> Result<bool> {
    match cli.command.clone() {
        Commands::Config {
            action: config::Action::Generate,
        } if !cli.insecure => {
            console.write(&::config::system::serialize_default())?;
            Ok(true)
        }
        Commands::Context { action } => {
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
                bail!(
                    "Authentication enrollment requires --insecure. Use 'muakctl auth --endpoint <ip>:<port> --insecure'."
                );
            }
            auth::enroll(endpoint, console).await?;
            Ok(true)
        }
        Commands::Update {
            version, config, ..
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
        | Commands::Process { .. }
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

/// Returns true when the user already has credentials for the target endpoint.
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

/// Handles commands that require a server connection.
async fn handle_cmd(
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
        Commands::Process { action } => {
            let mut client = ProcessServiceClient::new(channel);
            process::handle(&mut client, action, console).await
        }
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
            let options = install::Options {
                force,
                config,
                dry_run,
                allow_system_disk,
            };
            install::handle(&mut client, options, &endpoint, console).await
        }
        Commands::Update {
            version,
            config,
            force,
            offline,
        } => handle_update(endpoint, context, version, config, force, offline, console).await,
        Commands::Service { action, name } => {
            let mut client = ServiceStateServiceClient::new(channel);
            service::handle(&mut client, service::action(action, name), console).await
        }
        Commands::Disks { action, wide } => {
            let mut client = ProvisionServiceClient::new(channel);
            disks::handle(&mut client, action, wide, console).await
        }
        Commands::Dmesg { follow } => {
            let mut client = LogServiceClient::new(channel);
            dmesg::handle(&mut client, follow, console).await
        }
        Commands::Logs {
            service,
            tail,
            follow,
            level,
        } => {
            let mut client = LogServiceClient::new(channel);
            logs::handle(&mut client, service, tail, follow, level, console).await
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
        Commands::Apply { file } => {
            let mut client = ReconcileServiceClient::new(channel);
            resource::apply::handle(&mut client, &file, console).await
        }
        Commands::Get { resource, name } => {
            let mut client = ReconcileServiceClient::new(channel);
            resource::get::handle(&mut client, &resource, name.as_deref(), console).await
        }
        Commands::Watch { resource } => {
            let mut client = ReconcileServiceClient::new(channel);
            resource::watch::handle(&mut client, &resource, console).await
        }
        Commands::Describe { resource, name } => {
            let mut client = ReconcileServiceClient::new(channel);
            resource::describe::handle(&mut client, &resource, &name, console).await
        }
        Commands::Delete { resource, name } => {
            let mut client = ReconcileServiceClient::new(channel);
            resource::delete::handle(&mut client, &resource, &name, console).await
        }
        Commands::Context { .. } => bail!("Command not handled"),
    }
}

async fn handle_update(
    endpoint: String,
    context: Option<String>,
    version: Option<String>,
    config_path: Option<PathBuf>,
    force: bool,
    offline: bool,
    console: &Console,
) -> Result<()> {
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
