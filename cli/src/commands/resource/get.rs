use anyhow::Result;
use reconcile_client::catalog::ResolvedKind;
use reconcile_client::wire::object::Resource;
use serde_json::Value;
use tonic::transport::Channel;
use tui::console::Console;
use tui::style::Role;

use super::{render, resolve, view};
use crate::client::reconcile_service::reconcile_service_client::ReconcileServiceClient;
use crate::client::reconcile_service::{GetResourceRequest, ListResourcesRequest};

/// Lists or fetches resources of one kind and renders them as a table.
///
/// # Errors
///
/// Returns catalog resolution, transport, response parsing or formatting errors.
pub(crate) async fn handle(
    client: &mut ReconcileServiceClient<Channel>,
    resource: &str,
    name: Option<&str>,
    console: &Console,
) -> Result<()> {
    let kind = resolve(client, resource).await?;

    match name {
        Some(name) => single(client, &kind, name, console).await,
        None => list(client, &kind, console).await,
    }
}

async fn list(
    client: &mut ReconcileServiceClient<Channel>,
    kind: &ResolvedKind,
    console: &Console,
) -> Result<()> {
    let request = ListResourcesRequest {
        api_version: kind.api_version.clone(),
        collection: kind.plural.clone(),
    };
    let mut stream = client.list_resources(request).await?.into_inner();
    let mut items = Vec::new();
    while let Some(response) = stream.message().await? {
        for encoded in response.resources_json {
            items.push(parse_resource(&encoded)?);
        }
    }

    if items.is_empty() {
        console.line(Role::Warn, &format!("No {} found", kind.plural))?;
    } else {
        let table = view::resources(kind, &items);
        console.table(&render::tui_table(&table))?;
    }

    Ok(())
}

async fn single(
    client: &mut ReconcileServiceClient<Channel>,
    kind: &ResolvedKind,
    name: &str,
    console: &Console,
) -> Result<()> {
    let request = GetResourceRequest {
        api_version: kind.api_version.clone(),
        collection: kind.plural.clone(),
        name: name.to_owned(),
        columns: true,
    };
    let response = client.get_resource(request).await?.into_inner();
    let resource = parse_resource(&response.resource_json)?;
    let table = view::resources(kind, &[resource]);
    console.table(&render::tui_table(&table))?;

    Ok(())
}

fn parse_resource(encoded: &str) -> Result<Resource> {
    let value: Value = serde_json::from_str(encoded)?;

    Ok(Resource::parse(value)?)
}
