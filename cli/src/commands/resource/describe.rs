use anyhow::Result;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use serde_json::Value;
use tonic::transport::Channel;
use tui::console::Console;
use tui::style::Role;

use super::{render, resolve, view};
use crate::client::reconcile_service::GetResourceRequest;
use crate::client::reconcile_service::reconcile_service_client::ReconcileServiceClient;

/// Describes one resource with its metadata, spec, status and conditions.
///
/// # Errors
///
/// Returns catalog resolution, transport, response parsing or formatting errors.
pub(crate) async fn handle(
    client: &mut ReconcileServiceClient<Channel>,
    resource: &str,
    name: &str,
    console: &Console,
) -> Result<()> {
    let kind = resolve(client, resource).await?;
    let request = GetResourceRequest {
        api_version: kind.api_version.clone(),
        collection: kind.plural.clone(),
        name: name.to_owned(),
        columns: false,
    };
    let response = client.get_resource(request).await?.into_inner();
    let value: Value = serde_json::from_str(&response.resource_json)?;
    let resource = Resource::parse(value)?;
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
