use anyhow::Result;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use reconcile_client_unix::transport::ApiClient;
use serde_json::Value;
use tui::console::Console;
use tui::style::Role;

use super::{error, render};

/// Describes one resource with its metadata, spec, status and conditions.
///
/// # Errors
///
/// Returns catalog resolution, transport, API or response formatting errors.
pub(crate) async fn handle(
    client: &mut ApiClient,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let kind = client
        .resolve_alias(resource)
        .await
        .map_err(error::convert)?;
    let resource = client
        .get_resource(&kind, name)
        .await
        .map_err(error::convert)?;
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
    let rows = reconcile_view::metadata(resource);
    let table = reconcile_view::fields(&rows);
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
    let conditions = reconcile_view::condition_list(kind, resource);
    let Some(conditions) = conditions.filter(|conditions| !conditions.is_empty()) else {
        console.line(Role::Warn, "No conditions")?;

        return Ok(());
    };
    console.line(Role::Muted, "Conditions")?;
    let table = reconcile_view::conditions(conditions);
    console.table(&render::tui_table(&table))?;

    Ok(())
}
