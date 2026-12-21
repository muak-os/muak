use std::path::Path;

use anyhow::{Context as _, Result};
use tonic::transport::Channel;
use tui::console::Console;

use crate::client::reconcile_service::reconcile_service_client::ReconcileServiceClient;
use crate::client::reconcile_service::{ApplyResourcesRequest, ResourceKey};

/// Sends a resources TOML file to the daemon and prints one line per change.
///
/// # Errors
///
/// Returns file, transport or response formatting errors.
pub(crate) async fn handle(
    client: &mut ReconcileServiceClient<Channel>,
    file: &Path,
    console: &Console,
) -> Result<()> {
    let body = std::fs::read(file).with_context(|| format!("failed to read {}", file.display()))?;
    let response = client
        .apply_resources(ApplyResourcesRequest { body })
        .await?
        .into_inner();

    print_changes("created", &response.created, console)?;
    print_changes("updated", &response.updated, console)?;
    print_changes("deleted", &response.deleted, console)?;

    Ok(())
}

fn print_changes(verb: &str, keys: &[ResourceKey], console: &Console) -> Result<()> {
    for key in keys {
        console.success(&format!("{verb} {}/{}", key.kind, key.name))?;
    }

    Ok(())
}
