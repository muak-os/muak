use anyhow::Result;
use api_http::client::reconcile;
use reconcile_client::ops;
use reconcile_client::wire::identity::ResourceKey;
use tui::console::Console;

use super::REQUEST_TIMEOUT;
use crate::client::connection::Connection;

/// Sends resources TOML bytes to the daemon and prints one line per change.
///
/// # Errors
///
/// Returns transport or response formatting errors.
pub(crate) async fn handle(
    connection: &mut Connection,
    body: &[u8],
    console: &Console,
) -> Result<()> {
    let api = connection.connect().await?;
    let mut adapter = reconcile::Adapter::new(api, REQUEST_TIMEOUT);
    let result = ops::apply(&mut adapter, body)
        .await
        .map_err(reconcile::flatten_error)?;

    print_changes("created", &result.created, console)?;
    print_changes("updated", &result.updated, console)?;
    print_changes("deleted", &result.deleted, console)?;

    Ok(())
}

fn print_changes(verb: &str, keys: &[ResourceKey], console: &Console) -> Result<()> {
    for key in keys {
        console.success(&format!("{verb} {}/{}", key.kind, key.name))?;
    }

    Ok(())
}
