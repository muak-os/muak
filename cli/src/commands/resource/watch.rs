use anyhow::Result;
use tonic::transport::Channel;
use tui::console::Console;

use super::resolve;
use crate::client::reconcile_service::WatchResourcesRequest;
use crate::client::reconcile_service::reconcile_service_client::ReconcileServiceClient;

/// Streams raw NDJSON watch events for one kind until the stream ends.
///
/// # Errors
///
/// Returns catalog resolution, transport, stream or formatting errors.
pub(crate) async fn handle(
    client: &mut ReconcileServiceClient<Channel>,
    resource: &str,
    console: &Console,
) -> Result<()> {
    let kind = resolve(client, resource).await?;
    let request = WatchResourcesRequest {
        api_version: kind.api_version.clone(),
        collection: kind.plural.clone(),
        from: 0,
    };
    let mut stream = client.watch_resources(request).await?.into_inner();
    while let Some(message) = stream.message().await? {
        console.write(&format!("{}\n", message.line_json))?;
    }

    Ok(())
}
