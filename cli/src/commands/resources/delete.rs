//! `delete` command: remove one resource by kind and name.

use std::path::Path;

use anyhow::{Context as _, Result};
use tui::console::Console;

use super::{connect, lookup};

/// Handles the `delete` command: removes the named resource.
///
/// # Errors
///
/// Returns an error when the resource kind is unknown, the socket cannot be
/// reached, or the API rejects the delete.
pub async fn handle(socket: &Path, resource: &str, name: &str, console: &Console) -> Result<()> {
    let definition = lookup(resource)?;
    let client = connect(socket).await?;

    client
        .delete(definition.plural, name)
        .await
        .with_context(|| format!("cannot delete {} {name}", definition.plural))?;
    console.success(&format!("deleted {} {name}", definition.singular))?;

    Ok(())
}
