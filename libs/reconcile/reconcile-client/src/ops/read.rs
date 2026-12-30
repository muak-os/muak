//! Catalog and single resource read operations.

use crate::ResourceClient;
use crate::catalog::{Catalog, ResolvedKind};
use crate::error::{ClientError, ResolveError, WireError};
use crate::path::Target;
use crate::wire::object::Resource;

pub(super) async fn catalog<C: ResourceClient>(
    client: &mut C,
) -> Result<Catalog, ClientError<C::Error>> {
    let value = client.catalog().await.map_err(ClientError::Transport)?;

    Ok(Catalog::parse(&value)?)
}

pub(super) async fn resolve_kind<C: ResourceClient>(
    client: &mut C,
    api_version: &str,
    kind: &str,
) -> Result<ResolvedKind, ClientError<C::Error>> {
    let catalog = catalog(client).await?;

    Ok(catalog.resolve(api_version, kind)?.clone())
}

pub(super) async fn resolve_alias<C: ResourceClient>(
    client: &mut C,
    alias: &str,
) -> Result<ResolvedKind, ClientError<C::Error>> {
    let catalog = catalog(client).await?;
    catalog
        .resolve_alias(alias)
        .cloned()
        .ok_or_else(|| unknown_alias(alias))
}

pub(super) async fn get_resource<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    columns: bool,
) -> Result<Resource, ClientError<C::Error>> {
    let value = client
        .get_resource(target, columns)
        .await
        .map_err(ClientError::Transport)?;

    Ok(Resource::parse(value)?)
}

pub(super) async fn get_in<C: ResourceClient>(
    client: &mut C,
    api_version: &str,
    collection: &str,
    name: &str,
    columns: bool,
) -> Result<Resource, ClientError<C::Error>> {
    get_resource(client, Target::new(api_version, collection, name), columns).await
}

fn unknown_alias<E>(alias: &str) -> ClientError<E> {
    ClientError::Wire(WireError::from(ResolveError::UnknownAlias(
        alias.to_owned(),
    )))
}
