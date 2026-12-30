use anyhow::Result;
use api_http::client::reconcile;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::ops;
use reconcile_client::path::Target;
use tui::console::Console;
use tui::style::Role;

use super::{REQUEST_TIMEOUT, render, resolve, view};
use crate::client::connection::Connection;

/// Lists or fetches resources of one kind and renders them as a table.
///
/// # Errors
///
/// Returns catalog resolution, transport, response parsing or formatting errors.
pub(crate) async fn handle(
    connection: &mut Connection,
    resource: &str,
    name: Option<&str>,
    console: &Console,
) -> Result<()> {
    let kind = resolve(connection, resource).await?;

    match name {
        Some(name) => single(connection, &kind, name, console).await,
        None => list(connection, &kind, console).await,
    }
}

async fn list(connection: &mut Connection, kind: &ResolvedKind, console: &Console) -> Result<()> {
    let api = connection.connect().await?;
    let mut adapter = reconcile::Adapter::new(api, REQUEST_TIMEOUT);
    let snapshot = ops::list_all(&mut adapter, &kind.api_version, &kind.plural, true)
        .await
        .map_err(reconcile::flatten_error)?;
    let items = snapshot.into_resources();

    if items.is_empty() {
        console.line(Role::Warn, &format!("No {} found", kind.plural))?;
    } else {
        let table = view::resources(kind, &items);
        console.table(&render::tui_table(&table))?;
    }

    Ok(())
}

async fn single(
    connection: &mut Connection,
    kind: &ResolvedKind,
    name: &str,
    console: &Console,
) -> Result<()> {
    let api = connection.connect().await?;
    let mut adapter = reconcile::Adapter::new(api, REQUEST_TIMEOUT);
    let resource = ops::get_resource(
        &mut adapter,
        Target::new(&kind.api_version, &kind.plural, name),
        true,
    )
    .await
    .map_err(reconcile::flatten_error)?;
    let table = view::resources(kind, &[resource]);
    console.table(&render::tui_table(&table))?;

    Ok(())
}
