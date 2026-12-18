//! Catalog and single resource GET helpers.

use crate::catalog::{Catalog, ResolvedKind};
use crate::failure::ClientError;
use crate::path;
use crate::transport::{ApiClient, raw, response};
use crate::wire::object::Resource;

/// Fetches and parses the API catalog.
pub(super) async fn catalog(client: &mut ApiClient) -> Result<Catalog, ClientError> {
    let response = raw(client).request("GET", "/apis", None).await?;
    let response = response::ensure_success(response)?;
    let value = response::parse_json(&response)?;

    Catalog::parse(&value)
}

/// Fetches and parses one resource with optional computed columns.
pub(super) async fn get_resource(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
    columns: bool,
) -> Result<Resource, ClientError> {
    let target = path::get(kind, name, columns)?;
    let response = raw(client).request("GET", &target, None).await?;
    let response = response::ensure_success(response)?;
    let value = response::parse_json(&response)?;

    Resource::parse(value)
}
