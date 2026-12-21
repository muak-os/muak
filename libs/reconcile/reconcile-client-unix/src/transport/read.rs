//! Catalog and single resource GET helpers.

use reconcile_client::catalog::Catalog;
use reconcile_client::wire::object::Resource;

use crate::error::ClientError;
use crate::path;
use crate::transport::{ApiClient, raw, response};

pub(super) async fn catalog(client: &mut ApiClient) -> Result<Catalog, ClientError> {
    let response = raw(client).request("GET", "/apis", None).await?;
    let response = response::ensure_success(response)?;
    let value = response::parse_json(&response)?;

    Ok(Catalog::parse(&value)?)
}

pub(super) async fn get_resource(
    client: &mut ApiClient,
    api_version: &str,
    plural: &str,
    name: &str,
    columns: bool,
) -> Result<Resource, ClientError> {
    let target = path::get(api_version, plural, name, columns)?;
    let response = raw(client).request("GET", &target, None).await?;
    let response = response::ensure_success(response)?;
    let value = response::parse_json(&response)?;

    Ok(Resource::parse(value)?)
}
