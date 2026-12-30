//! Resource commands routed through `apid` to the reconciled HTTP API.

pub(crate) mod apply;
pub(crate) mod delete;
pub(crate) mod describe;
pub(crate) mod get;
mod render;
mod view;
pub(crate) mod watch;

use core::time::Duration;

use anyhow::{Context as _, Result};
use api_http::client::reconcile;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::ops;

use crate::Commands;
use crate::client::connection::Connection;

pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const WATCH_TIMEOUT: Duration = Duration::from_hours(24);

/// Returns whether the command is one of the reconcile resource commands.
#[must_use = "the dispatch decision must be used"]
pub(crate) const fn owns(command: &Commands) -> bool {
    matches!(
        command,
        Commands::Apply { .. }
            | Commands::Get { .. }
            | Commands::Watch { .. }
            | Commands::Describe { .. }
            | Commands::Delete { .. }
    )
}

/// Dispatches one resource command variant through the shared connection.
///
/// # Errors
///
/// Returns command resolution, transport, response or formatting errors.
pub(crate) async fn dispatch(
    command: Commands,
    apply_body: Option<Vec<u8>>,
    connection: &mut Connection,
    console: &tui::console::Console,
) -> Result<()> {
    match command {
        Commands::Apply { file } => {
            let body = apply_body.with_context(|| format!("failed to read {}", file.display()))?;
            apply::handle(connection, &body, console).await
        }
        Commands::Get { resource, name } => {
            get::handle(connection, &resource, name.as_deref(), console).await
        }
        Commands::Watch { resource } => watch::handle(connection, &resource, console).await,
        Commands::Describe { resource, name } => {
            describe::handle(connection, &resource, &name, console).await
        }
        Commands::Delete { resource, name } => {
            delete::handle(connection, &resource, &name, console).await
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
        | Commands::Version => anyhow::bail!("resource command expected"),
    }
}

/// Resolves a collection alias to a kind through the server catalog.
///
/// # Errors
///
/// Returns transport, catalog decoding or unknown resource errors.
pub(crate) async fn resolve(connection: &mut Connection, alias: &str) -> Result<ResolvedKind> {
    let api = connection.connect().await?;
    let mut adapter = reconcile::Adapter::new(api, REQUEST_TIMEOUT);
    let kind = ops::resolve_alias(&mut adapter, alias)
        .await
        .map_err(reconcile::flatten_error)?;

    Ok(kind)
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    #[test]
    fn resource_timeouts_match_contract() {
        // ARRANGE

        // ACT
        let request = super::REQUEST_TIMEOUT;
        let watch = super::WATCH_TIMEOUT;

        // ASSERT
        assert_eq!(request, Duration::from_secs(30));
        assert_eq!(watch, Duration::from_hours(24));
        assert_eq!(watch.as_secs(), 86_400);
    }
}
