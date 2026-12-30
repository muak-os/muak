use anyhow::Result;
use api_http::client::reconcile;
use reconcile_client::ops;
use reconcile_client::path::Target;
use tui::console::Console;

use super::{REQUEST_TIMEOUT, resolve};
use crate::client::connection::Connection;

/// Deletes one resource and prints its deleted identity.
///
/// # Errors
///
/// Returns catalog resolution, transport or response parsing errors.
pub(crate) async fn handle(
    connection: &mut Connection,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let kind = resolve(connection, resource).await?;
    let api = connection.connect().await?;
    let mut adapter = reconcile::Adapter::new(api, REQUEST_TIMEOUT);
    let key = ops::delete(
        &mut adapter,
        Target::new(&kind.api_version, &kind.plural, name),
        None,
    )
    .await
    .map_err(reconcile::flatten_error)?;
    console.success(&format!("deleted {}/{}", key.kind, key.name))?;

    Ok(())
}
