//! Resource commands talking directly to the `reconciled` Unix socket.

mod apply;
mod catalog;
mod delete;
mod describe;
mod error;
mod get;
mod render;
mod watch;

use std::path::Path;

use anyhow::{Context as _, Result};
use reconcile_api_unix::client::Client;
use tui::console::Console;

use crate::{Cli, Commands};

/// Default Unix socket path of the `reconciled` daemon.
pub(crate) const DEFAULT_SOCKET_PATH: &str = "/run/reconcile/reconciled.sock";

/// Runs a resource command against the daemon socket, returning false for other commands.
///
/// # Errors
///
/// Returns any connection, request, parsing or API error reported by the resource command.
pub(crate) async fn try_run(cli: &Cli, console: &Console) -> Result<bool> {
    if !matches!(
        &cli.command,
        Commands::Apply { .. }
            | Commands::Get { .. }
            | Commands::Watch { .. }
            | Commands::Describe { .. }
            | Commands::Delete { .. }
    ) {
        return Ok(false);
    }

    let socket = cli
        .socket
        .as_deref()
        .unwrap_or(Path::new(DEFAULT_SOCKET_PATH));
    let mut client = connect(socket).await?;
    let command = &cli.command;
    match *command {
        Commands::Apply { ref file } => apply::handle(&mut client, file, console).await?,
        Commands::Get {
            ref resource,
            ref name,
        } => get::handle(&mut client, resource, name.as_deref(), console).await?,
        Commands::Watch { ref resource } => {
            watch::handle(&mut client, resource, console).await?;
        }
        Commands::Describe {
            ref resource,
            ref name,
        } => describe::handle(&mut client, resource, name, console).await?,
        Commands::Delete {
            ref resource,
            ref name,
        } => delete::handle(&mut client, resource, name, console).await?,
        Commands::Auth { .. }
        | Commands::Process { .. }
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
        | Commands::Version => return Ok(false),
    }

    Ok(true)
}

async fn connect(socket: &Path) -> Result<Client> {
    let connected = Client::connect(socket).await;

    connected.with_context(|| format!("failed to connect to {}", socket.display()))
}

#[cfg(test)]
mod tests {
    fn strip_comments(manifest: &str) -> String {
        manifest
            .lines()
            .map(|line| line.split_once('#').map_or(line, |(code, _)| code))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn has_kind_dependency(manifest: &str) -> bool {
        const KINDS: [&str; 2] = ["net-resource", "net-controller"];
        manifest
            .lines()
            .any(|line| line_has_kind_dependency(line, &KINDS))
    }

    fn line_has_kind_dependency(line: &str, kinds: &[&str; 2]) -> bool {
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        let key = key.trim().trim_matches('"');
        if kinds.contains(&key) {
            return true;
        }
        let compact = value.replace([' ', '\t'], "");

        kinds
            .iter()
            .any(|kind| compact.contains(&format!("package=\"{kind}\"")))
    }

    #[test]
    fn manifest_has_no_direct_kind_crate_dependency() {
        // ARRANGE
        let manifest = strip_comments(include_str!("../../../Cargo.toml"));

        // ACT
        let has_kind_dependency = has_kind_dependency(&manifest);

        // ASSERT
        assert!(!has_kind_dependency);
    }

    #[test]
    fn kind_dependency_detection_handles_comments_and_renames() {
        // ARRANGE
        let commented = strip_comments(
            "# net-resource = { workspace = true }\nreconciled = { workspace = true }\n",
        );
        let renamed =
            strip_comments("network = { package = \"net-resource\", workspace = true }\n");
        let direct = strip_comments("net-controller = { workspace = true }\n");

        // ACT
        let commented_has = has_kind_dependency(&commented);
        let renamed_has = has_kind_dependency(&renamed);
        let direct_has = has_kind_dependency(&direct);

        // ASSERT
        assert!(!commented_has);
        assert!(renamed_has);
        assert!(direct_has);
    }

    #[test]
    fn default_socket_path_matches_the_daemon_contract() {
        // ARRANGE
        let expected = "/run/reconcile/reconciled.sock";

        // ACT
        let path = super::DEFAULT_SOCKET_PATH;

        // ASSERT
        assert_eq!(path, expected);
    }
}
