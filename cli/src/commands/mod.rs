pub mod auth;
pub mod config;
mod consent;
pub mod context;
pub mod disks;
pub mod dmesg;
pub mod failure;
pub mod install;
pub mod logs;
mod offline;
pub mod power;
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
use anyhow::{Context as _, Result};
pub(crate) use failure::Failure;
use tui::console::Console;

use crate::client::connection::{self, ResolvedHttp};
use crate::commands::install::Options;
use crate::{Cli, Commands};

/// Routes CLI commands to their handlers.
pub(crate) async fn run(cli: Cli, console: &Console) -> Result<()> {
    let apply_body = read_apply_file(&cli.command)?;
    if offline::handle(&cli, console).await? {
        return Ok(());
    }

    let skip_preflight = cli.skip_version_check || matches!(cli.command, Commands::Version);
    let resolved = connection::resolve_http(&cli, skip_preflight, console).await?;

    if resource::owns(&cli.command) {
        let mut resolved = resolved;
        return resource::dispatch(cli.command, apply_body, &mut resolved.connection, console)
            .await;
    }
    handle_http_cmd(cli, resolved, console).await
}

fn read_apply_file(command: &Commands) -> Result<Option<Vec<u8>>> {
    match *command {
        Commands::Apply { ref file } => {
            let bytes = std::fs::read(file)
                .with_context(|| format!("failed to read {}", file.display()))?;

            Ok(Some(bytes))
        }
        Commands::Auth { .. }
        | Commands::Security { .. }
        | Commands::Service { .. }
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
        | Commands::Dmesg { .. }
        | Commands::Logs { .. }
        | Commands::Get { .. }
        | Commands::Watch { .. }
        | Commands::Describe { .. }
        | Commands::Delete { .. }
        | Commands::Version => Ok(None),
    }
}

async fn handle_http_cmd(cli: Cli, mut resolved: ResolvedHttp, console: &Console) -> Result<()> {
    match cli.command {
        Commands::Logs {
            service,
            tail,
            follow,
            level,
        } => {
            logs::handle(
                &mut resolved.connection,
                service,
                tail,
                follow,
                level,
                console,
            )
            .await
        }
        Commands::Dmesg { follow } => {
            dmesg::handle(&mut resolved.connection, follow, console).await
        }
        Commands::Service { action, name } => {
            service::handle(
                &mut resolved.connection,
                service::action(action, name),
                console,
            )
            .await
        }
        Commands::Auth { action } => {
            let action = action.ok_or_else(|| anyhow::anyhow!("Auth action missing"))?;

            auth::handle(&mut resolved.connection, action, console).await
        }
        Commands::Config { action } => {
            config::handle(&mut resolved.connection, action, console).await
        }
        Commands::Rollback { action } => {
            rollback::handle(&mut resolved.connection, action, console).await
        }
        Commands::Security { action } => {
            security::handle(&mut resolved.connection, action, console).await
        }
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

            handle_install(&mut resolved, options, console).await
        }
        Commands::Update {
            version,
            config: config_path,
            force,
            offline,
        } => handle_update(&mut resolved, version, config_path, force, offline, console).await,
        Commands::Disks { action, wide } => {
            disks::handle(&mut resolved.connection, action, wide, console).await
        }
        Commands::Reset { dry_run, yes } => {
            reset::handle(
                &mut resolved.connection,
                dry_run,
                yes,
                resolved.context_name,
                console,
            )
            .await
        }
        Commands::Reboot => power::reboot(&mut resolved.connection, console).await,
        Commands::Shutdown { yes } => power::shutdown(&mut resolved.connection, console, yes).await,
        Commands::Version => version::handle(&mut resolved.connection, console).await,
        Commands::Vm { action } => vm::handle(&mut resolved.connection, action, console).await,
        Commands::Apply { .. }
        | Commands::Get { .. }
        | Commands::Watch { .. }
        | Commands::Describe { .. }
        | Commands::Delete { .. }
        | Commands::Context { .. } => anyhow::bail!("Command not handled"),
    }
}

async fn handle_install(
    resolved: &mut ResolvedHttp,
    options: Options,
    console: &Console,
) -> Result<()> {
    let mut config = match resolved.config.take() {
        Some(config) => config,
        None => ClientConfig::load()?,
    };

    install::handle(
        &mut resolved.connection,
        options,
        &resolved.endpoint,
        &mut config,
        console,
    )
    .await
}

async fn handle_update(
    resolved: &mut ResolvedHttp,
    version: Option<String>,
    config_path: Option<PathBuf>,
    force: bool,
    offline: bool,
    console: &Console,
) -> Result<()> {
    if resolved.context_name.is_none() {
        anyhow::bail!(
            "'update' requires an installed system and cannot be used in maintenance mode!"
        );
    }

    update::handle(
        &mut resolved.connection,
        version,
        config_path,
        force,
        offline,
        console,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::read_apply_file;
    use crate::Commands;

    #[test]
    fn read_apply_file_reads_bytes_before_connecting() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("resources.toml");
        std::fs::write(&path, b"api_version = \"v1\"\n").expect("write file");
        let command = Commands::Apply { file: path };

        // ACT
        let body = read_apply_file(&command).unwrap().expect("apply body");

        // ASSERT
        assert_eq!(body, b"api_version = \"v1\"\n");
    }

    #[test]
    fn read_apply_file_reports_missing_file_context() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("missing.toml");
        let expected = format!("failed to read {}", path.display());
        let command = Commands::Apply { file: path };

        // ACT
        let error = read_apply_file(&command).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains(&expected), "{error}");
    }
}
