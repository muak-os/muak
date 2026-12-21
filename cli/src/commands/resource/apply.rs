use std::path::Path;

use anyhow::{Context as _, Result};
use reconcile_client_unix::transport::{ApiClient, ApplyResult};
use tui::console::Console;

use super::error;

/// Sends a resources TOML file to the daemon and prints one line per change.
///
/// # Errors
///
/// Returns file, transport, API or response parsing errors.
pub(crate) async fn handle(client: &mut ApiClient, file: &Path, console: &Console) -> Result<()> {
    let bytes =
        std::fs::read(file).with_context(|| format!("failed to read {}", file.display()))?;
    let result = client
        .apply("application/toml", &bytes)
        .await
        .map_err(error::convert)?;

    print_changes(&result, console)
}

fn print_changes(result: &ApplyResult, console: &Console) -> Result<()> {
    for (verb, keys) in [
        ("created", &result.created),
        ("updated", &result.updated),
        ("deleted", &result.deleted),
    ] {
        for key in keys {
            console.success(&format!("{verb} {}/{}", key.kind, key.name))?;
        }
    }

    Ok(())
}
