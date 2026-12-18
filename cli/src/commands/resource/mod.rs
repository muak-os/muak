//! Resource commands talking directly to the `reconciled` Unix socket.

mod apply;
mod delete;
mod describe;
mod error;
mod get;
mod render;
mod watch;

use std::path::Path;

use anyhow::Result;
use reconcile_client::transport::ApiClient;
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

    let mut client = ApiClient::connect(socket_path(cli))
        .await
        .map_err(error::convert)?;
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

fn socket_path(cli: &Cli) -> &Path {
    cli.socket
        .as_deref()
        .unwrap_or(Path::new(DEFAULT_SOCKET_PATH))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::socket_path;
    use crate::{Cli, Commands, OutputFlags};

    const FORBIDDEN_KINDS: [&str; 3] = ["network", "net-controller", "net-resource"];

    fn strip_comments(manifest: &str) -> String {
        manifest
            .lines()
            .map(|line| line.split_once('#').map_or(line, |(code, _)| code))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn dependency_table_kind(header: &str) -> Option<&str> {
        let inner = header.strip_prefix('[')?.strip_suffix(']')?.trim();
        let (section, name) = inner.split_once('.')?;
        if matches!(
            section.trim(),
            "dependencies" | "dev-dependencies" | "build-dependencies"
        ) {
            return Some(name.trim().trim_matches('"'));
        }

        None
    }

    fn has_kind_dependency(manifest: &str) -> bool {
        let mut dependency_section = false;

        manifest
            .lines()
            .any(|line| line_has_forbidden_dependency(line, &mut dependency_section))
    }

    fn line_has_forbidden_dependency(line: &str, dependency_section: &mut bool) -> bool {
        let trimmed = line.trim();
        if let Some(kind) = dependency_table_kind(trimmed) {
            *dependency_section = true;

            return FORBIDDEN_KINDS.contains(&kind);
        }
        *dependency_section = *dependency_section && !trimmed.starts_with('[');
        line_has_kind_dependency(trimmed, &FORBIDDEN_KINDS)
            || (*dependency_section && package_line_matches(trimmed, &FORBIDDEN_KINDS))
    }

    fn line_has_kind_dependency(line: &str, kinds: &[&str]) -> bool {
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

    fn package_line_matches(line: &str, kinds: &[&str]) -> bool {
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        if key.trim() != "package" {
            return false;
        }
        let package = value.trim().trim_matches('"');

        kinds.contains(&package)
    }

    fn cli(socket: Option<&str>) -> Cli {
        Cli {
            endpoint: None,
            context: None,
            socket: socket.map(PathBuf::from),
            insecure: false,
            skip_version_check: false,
            output: OutputFlags {
                quiet: false,
                no_color: false,
                verbose: false,
            },
            command: Commands::Version,
        }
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
        let renamed = strip_comments("links = { package = \"net-resource\", workspace = true }\n");
        let controller_renamed =
            strip_comments("controller = { package = \"net-controller\", workspace = true }\n");
        let direct = strip_comments("net-controller = { workspace = true }\n");
        let network = strip_comments("network = { workspace = true }\n");

        // ACT
        let commented_has = has_kind_dependency(&commented);
        let renamed_has = has_kind_dependency(&renamed);
        let controller_renamed_has = has_kind_dependency(&controller_renamed);
        let direct_has = has_kind_dependency(&direct);
        let network_has = has_kind_dependency(&network);

        // ASSERT
        assert!(!commented_has);
        assert!(renamed_has);
        assert!(controller_renamed_has);
        assert!(direct_has);
        assert!(network_has);
    }

    #[test]
    fn table_style_kind_dependencies_are_detected() {
        // ARRANGE
        let direct_tables = [
            strip_comments("[dependencies.network]\nversion = \"1\"\n"),
            strip_comments("[dev-dependencies.net-controller]\nversion = \"1\"\n"),
            strip_comments("[build-dependencies.net-resource]\nversion = \"1\"\n"),
        ];
        let renamed_table = strip_comments("[dependencies.links]\npackage = \"net-resource\"\n");
        let commented_table =
            strip_comments("[dependencies.links]\n# package = \"net-resource\"\n");
        let unrelated_table = strip_comments("[dependencies.reconciled]\nversion = \"1\"\n");

        // ACT
        let direct_results = direct_tables.map(|table| has_kind_dependency(&table));
        let renamed_has = has_kind_dependency(&renamed_table);
        let commented_has = has_kind_dependency(&commented_table);
        let unrelated_has = has_kind_dependency(&unrelated_table);

        // ASSERT
        assert_eq!(direct_results, [true, true, true]);
        assert!(renamed_has);
        assert!(!commented_has);
        assert!(!unrelated_has);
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

    #[test]
    fn socket_path_uses_override_or_default() {
        // ARRANGE
        let custom = cli(Some("/tmp/custom.sock"));
        let default = cli(None);

        // ACT
        let custom_path = socket_path(&custom);
        let default_path = socket_path(&default);

        // ASSERT
        assert_eq!(custom_path, Path::new("/tmp/custom.sock"));
        assert_eq!(default_path, Path::new("/run/reconcile/reconciled.sock"));
    }
}
