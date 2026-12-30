//! Apply, delete, status, and finalizer write operations.

use serde_json::Value;

use crate::ResourceClient;
use crate::error::ClientError;
use crate::path::Target;
use crate::wire::identity::{Precondition, ResourceKey};
use crate::wire::response::{
    ApplyResult, parse_apply_result, parse_resource_key, parse_resource_version,
};

pub(super) async fn apply<C: ResourceClient>(
    client: &mut C,
    body: &[u8],
) -> Result<ApplyResult, ClientError<C::Error>> {
    let value = client.apply(body).await.map_err(ClientError::Transport)?;

    Ok(parse_apply_result(&value)?)
}

pub(super) async fn delete<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    pins: Option<Precondition>,
) -> Result<ResourceKey, ClientError<C::Error>> {
    let value = client
        .delete_resource(target, pins)
        .await
        .map_err(ClientError::Transport)?;

    Ok(parse_resource_key(&value, "invalid delete response")?)
}

pub(super) async fn update_status<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    pins: Precondition,
    observed_generation: u64,
    status: &Value,
) -> Result<u64, ClientError<C::Error>> {
    let value = client
        .update_status(target, pins, observed_generation, status)
        .await
        .map_err(ClientError::Transport)?;

    Ok(parse_resource_version(&value)?)
}

pub(super) async fn update_finalizers<C: ResourceClient>(
    client: &mut C,
    target: Target<'_>,
    pins: Precondition,
    finalizers: &[String],
) -> Result<u64, ClientError<C::Error>> {
    let value = client
        .update_finalizers(target, pins, finalizers)
        .await
        .map_err(ClientError::Transport)?;

    Ok(parse_resource_version(&value)?)
}
