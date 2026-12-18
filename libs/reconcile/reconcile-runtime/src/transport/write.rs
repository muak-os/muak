//! Status, finalizer, and delete write helpers with precondition pins.

use serde_json::{Value, json};

use crate::discovery::ResolvedKind;
use crate::failure::RuntimeError;
use crate::transport::{ApiClient, path, raw, response};
use crate::wire::identity::Precondition;

pub(super) async fn update_status(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
    precondition: Precondition,
    observed_generation: u64,
    status: Value,
) -> Result<u64, RuntimeError> {
    let body = json!({
        "observed_generation": observed_generation,
        "status": status
    });
    let bytes = serde_json::to_vec(&body)?;
    let target = path::pins(&path::status(kind, name)?, precondition);
    let response = raw(client).request("PUT", &target, Some(&bytes)).await?;
    let response = response::ensure_success(response)?;

    response::parse_resource_version(&response)
}

pub(super) async fn update_finalizers(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
    precondition: Precondition,
    finalizers: &[String],
) -> Result<u64, RuntimeError> {
    let body = json!({"finalizers": finalizers});
    let bytes = serde_json::to_vec(&body)?;
    let target = path::pins(&path::finalizers(kind, name)?, precondition);
    let response = raw(client).request("PUT", &target, Some(&bytes)).await?;
    let response = response::ensure_success(response)?;

    response::parse_resource_version(&response)
}

pub(super) async fn delete_resource(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
    precondition: Precondition,
) -> Result<(), RuntimeError> {
    let target = path::pins(&path::resource(kind, name)?, precondition);
    let response = raw(client).request("DELETE", &target, None).await?;
    let _response = response::ensure_success(response)?;

    Ok(())
}
