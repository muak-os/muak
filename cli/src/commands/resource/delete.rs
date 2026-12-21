use anyhow::{Result, anyhow};
use tonic::transport::Channel;
use tui::console::Console;

use super::resolve;
use crate::client::reconcile_service::DeleteResourceRequest;
use crate::client::reconcile_service::reconcile_service_client::ReconcileServiceClient;

/// Deletes one resource and prints its deleted identity.
///
/// # Errors
///
/// Returns catalog resolution, transport or missing response errors.
pub(crate) async fn handle(
    client: &mut ReconcileServiceClient<Channel>,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let kind = resolve(client, resource).await?;
    let request = DeleteResourceRequest {
        api_version: kind.api_version.clone(),
        collection: kind.plural.clone(),
        name: name.to_owned(),
    };
    let response = client.delete_resource(request).await?.into_inner();
    let key = response
        .key
        .ok_or_else(|| anyhow!("delete response missing resource key"))?;
    console.success(&format!("deleted {}/{}", key.kind, key.name))?;

    Ok(())
}
