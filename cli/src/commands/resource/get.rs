use anyhow::{Result, anyhow};
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::transport::ApiClient;
use reconcile_client::wire::object::Resource;
use tui::console::Console;
use tui::style::Role;

use super::{error, render};

/// Lists or fetches resources of one kind and renders them as a table.
///
/// # Errors
///
/// Returns catalog resolution, transport, API or response parsing errors.
pub(crate) async fn handle(
    client: &mut ApiClient,
    resource: &str,
    name: Option<&str>,
    console: &Console,
) -> Result<()> {
    let catalog = client.catalog().await.map_err(error::convert)?;
    let kind = catalog
        .resolve_alias(resource)
        .ok_or_else(|| anyhow!("unknown resource '{resource}'"))?;

    match name {
        Some(name) => single(client, kind, name, console).await,
        None => list(client, kind, console).await,
    }
}

async fn list(client: &mut ApiClient, kind: &ResolvedKind, console: &Console) -> Result<()> {
    let snapshot = client
        .list_all_columns(kind)
        .await
        .map_err(error::convert)?;
    let items = snapshot
        .items
        .into_values()
        .map(Resource::into_value)
        .collect::<Vec<_>>();
    if items.is_empty() {
        console.line(Role::Warn, &format!("No {} found", kind.plural))?;
    } else {
        console.table(&render::resources_table(kind, &items))?;
    }

    Ok(())
}

async fn single(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
    console: &Console,
) -> Result<()> {
    let resource = client
        .get_resource_with_columns(kind, name)
        .await
        .map_err(error::convert)?;
    let value = resource.into_value();
    console.table(&render::resources_table(kind, &[value]))?;

    Ok(())
}
