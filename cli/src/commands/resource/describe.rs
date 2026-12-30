use anyhow::Result;
use api_http::client::reconcile;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::ops;
use reconcile_client::path::Target;
use reconcile_client::wire::object::Resource;
use serde_json::Value;
use tui::console::Console;
use tui::style::Role;

use super::{REQUEST_TIMEOUT, render, resolve, view};
use crate::client::connection::Connection;

/// Describes one resource with its metadata, spec, status and conditions.
///
/// # Errors
///
/// Returns catalog resolution, transport, response parsing or formatting errors.
pub(crate) async fn handle(
    connection: &mut Connection,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let kind = resolve(connection, resource).await?;
    let api = connection.connect().await?;
    let mut adapter = reconcile::Adapter::new(api, REQUEST_TIMEOUT);
    let resource = ops::get_resource(
        &mut adapter,
        Target::new(&kind.api_version, &kind.plural, name),
        false,
    )
    .await
    .map_err(reconcile::flatten_error)?;
    print_metadata(&resource, console)?;
    print_section("Spec", resource.spec(), console)?;
    if kind.status
        && let Some(status) = resource.status()
    {
        print_section("Status", status, console)?;
    }
    print_conditions(&kind, &resource, console)?;

    Ok(())
}

fn print_metadata(resource: &Resource, console: &Console) -> Result<()> {
    let rows = view::metadata(resource);
    let table = view::fields(&rows);
    console.table(&render::tui_table(&table))?;

    Ok(())
}

fn print_section(heading: &str, value: &Value, console: &Console) -> Result<()> {
    console.line(Role::Muted, heading)?;
    let pretty = serde_json::to_string_pretty(value)?;
    console.write(&format!("{pretty}\n"))?;

    Ok(())
}

fn print_conditions(kind: &ResolvedKind, resource: &Resource, console: &Console) -> Result<()> {
    let conditions = view::condition_list(kind, resource);
    let Some(conditions) = conditions.filter(|conditions| !conditions.is_empty()) else {
        console.line(Role::Warn, "No conditions")?;

        return Ok(());
    };
    console.line(Role::Muted, "Conditions")?;
    let table = view::conditions(conditions);
    console.table(&render::tui_table(&table))?;

    Ok(())
}
