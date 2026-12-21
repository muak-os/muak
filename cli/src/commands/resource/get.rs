use anyhow::Result;
use api_http::client::reconcile;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use serde_json::Value;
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
    let client = connection.connect().await?;
    let values = reconcile::list_all(
        client,
        &kind.api_version,
        &kind.plural,
        true,
        REQUEST_TIMEOUT,
    )
    .await?;
    let items = parse_items(values)?;

    if items.is_empty() {
        console.line(Role::Warn, &format!("No {} found", kind.plural))?;
    } else {
        let table = view::resources(kind, &items);
        console.table(&render::tui_table(&table))?;
    }

    Ok(())
}

fn parse_items(values: Vec<Value>) -> Result<Vec<Resource>> {
    let mut items = Vec::with_capacity(values.len());
    for value in values {
        items.push(Resource::parse(value)?);
    }

    Ok(items)
}

async fn single(
    connection: &mut Connection,
    kind: &ResolvedKind,
    name: &str,
    console: &Console,
) -> Result<()> {
    let client = connection.connect().await?;
    let value = reconcile::get(
        client,
        &kind.api_version,
        &kind.plural,
        name,
        true,
        REQUEST_TIMEOUT,
    )
    .await?;
    let resource = Resource::parse(value)?;
    let table = view::resources(kind, &[resource]);
    console.table(&render::tui_table(&table))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use reconcile_client::wire::object::Resource;
    use serde_json::json;

    use super::parse_items;

    fn resource(name: &str) -> serde_json::Value {
        json!({
            "api_version": "network.muak.dev/v1alpha1",
            "kind": "Link",
            "name": name,
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {},
        })
    }

    #[test]
    fn parsed_items_preserve_page_order() {
        // ARRANGE
        let values = vec![resource("link0"), resource("link1")];

        // ACT
        let items = parse_items(values).unwrap();

        // ASSERT
        assert_eq!(
            items.iter().map(Resource::name).collect::<Vec<_>>(),
            ["link0", "link1"]
        );
    }

    #[test]
    fn malformed_item_reports_a_decode_error() {
        // ARRANGE
        let values = vec![json!({"name": "link0"})];

        // ACT
        let error = parse_items(values).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("missing"), "{error}");
    }
}
