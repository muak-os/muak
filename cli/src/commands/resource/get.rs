use anyhow::Result;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client_unix::transport::ApiClient;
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
    let kind = client
        .resolve_alias(resource)
        .await
        .map_err(error::convert)?;

    match name {
        Some(name) => single(client, &kind, name, console).await,
        None => list(client, &kind, console).await,
    }
}

async fn list(client: &mut ApiClient, kind: &ResolvedKind, console: &Console) -> Result<()> {
    let snapshot = client
        .list_all_columns(kind)
        .await
        .map_err(error::convert)?;
    let items = snapshot.into_resources();
    if items.is_empty() {
        console.line(Role::Warn, &format!("No {} found", kind.plural))?;
    } else {
        let table = reconcile_view::resources(kind, &items);
        console.table(&render::tui_table(&table))?;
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
    let table = reconcile_view::resources(kind, &[resource]);
    console.table(&render::tui_table(&table))?;

    Ok(())
}
