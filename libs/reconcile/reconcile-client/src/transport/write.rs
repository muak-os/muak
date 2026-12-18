//! Status, finalizer, delete, and apply write helpers.

use serde_json::{Value, json};

use crate::catalog::ResolvedKind;
use crate::failure::ClientError;
use crate::path;
use crate::transport::{ApiClient, raw, response};
use crate::wire::identity::{Precondition, ResourceKey};

/// Replaces resource status with pinned preconditions.
pub(super) async fn update_status(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
    precondition: Precondition,
    observed_generation: u64,
    status: Value,
) -> Result<u64, ClientError> {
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

/// Replaces resource finalizers with pinned preconditions.
pub(super) async fn update_finalizers(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
    precondition: Precondition,
    finalizers: &[String],
) -> Result<u64, ClientError> {
    let body = json!({"finalizers": finalizers});
    let bytes = serde_json::to_vec(&body)?;
    let target = path::pins(&path::finalizers(kind, name)?, precondition);
    let response = raw(client).request("PUT", &target, Some(&bytes)).await?;
    let response = response::ensure_success(response)?;

    response::parse_resource_version(&response)
}

/// Deletes a resource with pinned preconditions.
pub(super) async fn delete_resource(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
    precondition: Precondition,
) -> Result<(), ClientError> {
    let target = path::pins(&path::resource(kind, name)?, precondition);
    let response = raw(client).request("DELETE", &target, None).await?;
    let _response = response::ensure_success(response)?;

    Ok(())
}

/// Deletes a resource without preconditions and returns its identity.
pub(super) async fn delete_resource_unpinned(
    client: &mut ApiClient,
    kind: &ResolvedKind,
    name: &str,
) -> Result<ResourceKey, ClientError> {
    let target = path::resource(kind, name)?;
    let response = raw(client).request("DELETE", &target, None).await?;
    let response = response::ensure_success(response)?;
    let value = response::parse_json(&response)?;

    parse_key(&value)
}

/// Posts a raw apply body with an explicit content type.
pub(super) async fn apply(
    client: &mut ApiClient,
    content_type: &str,
    body: &[u8],
) -> Result<Value, ClientError> {
    let response = raw(client)
        .request_with_content_type("POST", "/apply", Some(content_type), Some(body))
        .await?;
    let response = response::ensure_success(response)?;

    response::parse_json(&response)
}

fn parse_key(value: &Value) -> Result<ResourceKey, ClientError> {
    let object = value
        .as_object()
        .ok_or_else(|| ClientError::decode("invalid delete response: expected a JSON object"))?;

    Ok(ResourceKey {
        api_version: key_field(object, "api_version")?,
        kind: key_field(object, "kind")?,
        name: key_field(object, "name")?,
    })
}

fn key_field(object: &serde_json::Map<String, Value>, field: &str) -> Result<String, ClientError> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ClientError::decode(format!("invalid delete response: missing {field}")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_key;

    #[test]
    fn parses_key_fields() {
        // ARRANGE
        let value = json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": "one",
            "resource_version": 3_u64,
        });

        // ACT
        let key = parse_key(&value).unwrap();

        // ASSERT
        assert_eq!(key.api_version, "example.test/v1");
        assert_eq!(key.kind, "Widget");
        assert_eq!(key.name, "one");
    }

    #[test]
    fn rejects_non_object_and_missing_key_fields() {
        // ARRANGE
        let cases = [
            (json!([]), "expected a JSON object"),
            (
                json!({"kind": "Widget", "name": "one"}),
                "missing api_version",
            ),
            (json!({"api_version": "v1", "name": "one"}), "missing kind"),
            (
                json!({"api_version": "v1", "kind": "Widget"}),
                "missing name",
            ),
        ];

        // ACT
        let errors = cases
            .iter()
            .map(|case| parse_key(&case.0).unwrap_err().to_string())
            .collect::<Vec<_>>();

        // ASSERT
        for (case, error) in cases.iter().zip(errors.iter()) {
            assert!(error.contains(case.1), "{error}");
        }
    }
}
