//! Status, finalizer, delete, and apply write helpers.

use reconcile_client::wire::identity::{Precondition, ResourceKey};
use serde_json::{Value, json};

use crate::error::ClientError;
use crate::path;
use crate::transport::{ApiClient, ApplyResult, raw, response};

pub(super) async fn update_status(
    client: &mut ApiClient,
    api_version: &str,
    plural: &str,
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
    let target = path::pins(&path::status(api_version, plural, name)?, precondition);
    let response = raw(client).request("PUT", &target, Some(&bytes)).await?;
    let response = response::ensure_success(response)?;

    response::parse_resource_version(&response)
}

pub(super) async fn update_finalizers(
    client: &mut ApiClient,
    api_version: &str,
    plural: &str,
    name: &str,
    precondition: Precondition,
    finalizers: &[String],
) -> Result<u64, ClientError> {
    let body = json!({"finalizers": finalizers});
    let bytes = serde_json::to_vec(&body)?;
    let target = path::pins(&path::finalizers(api_version, plural, name)?, precondition);
    let response = raw(client).request("PUT", &target, Some(&bytes)).await?;
    let response = response::ensure_success(response)?;

    response::parse_resource_version(&response)
}

pub(super) async fn delete_resource(
    client: &mut ApiClient,
    api_version: &str,
    plural: &str,
    name: &str,
    precondition: Precondition,
) -> Result<(), ClientError> {
    let target = path::pins(&path::resource(api_version, plural, name)?, precondition);
    let response = raw(client).request("DELETE", &target, None).await?;
    let _response = response::ensure_success(response)?;

    Ok(())
}

pub(super) async fn delete_resource_unpinned(
    client: &mut ApiClient,
    api_version: &str,
    plural: &str,
    name: &str,
) -> Result<ResourceKey, ClientError> {
    let target = path::resource(api_version, plural, name)?;
    let response = raw(client).request("DELETE", &target, None).await?;
    let response = response::ensure_success(response)?;
    let value = response::parse_json(&response)?;

    parse_key(&value, "invalid delete response")
}

pub(super) async fn apply(client: &mut ApiClient, body: &[u8]) -> Result<ApplyResult, ClientError> {
    let response = raw(client)
        .request_with_content_type("POST", "/apply", Some("application/toml"), Some(body))
        .await?;
    let response = response::ensure_success(response)?;
    let value = response::parse_json(&response)?;

    parse_apply_result(&value)
}

fn parse_apply_result(value: &Value) -> Result<ApplyResult, ClientError> {
    let object = value
        .as_object()
        .ok_or_else(|| ClientError::decode("invalid apply response: expected a JSON object"))?;
    let created = apply_keys(object, "created")?;
    let updated = apply_keys(object, "updated")?;
    let deleted = apply_keys(object, "deleted")?;
    let resource_version = object
        .get("resource_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| ClientError::decode("invalid apply response: invalid resource_version"))?;

    Ok(ApplyResult {
        created,
        updated,
        deleted,
        resource_version,
    })
}

fn apply_keys(
    object: &serde_json::Map<String, Value>,
    field: &str,
) -> Result<Vec<ResourceKey>, ClientError> {
    let entries = object.get(field).and_then(Value::as_array).ok_or_else(|| {
        ClientError::decode(format!(
            "invalid apply response: '{field}' must be an array"
        ))
    })?;

    entries
        .iter()
        .map(|entry| parse_key(entry, "invalid apply response"))
        .collect()
}

fn parse_key(value: &Value, context: &str) -> Result<ResourceKey, ClientError> {
    let object = value
        .as_object()
        .ok_or_else(|| ClientError::decode(format!("{context}: expected a JSON object")))?;

    Ok(ResourceKey {
        api_version: key_field(object, "api_version", context)?,
        kind: key_field(object, "kind", context)?,
        name: key_field(object, "name", context)?,
    })
}

fn key_field(
    object: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> Result<String, ClientError> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ClientError::decode(format!("{context}: missing {field}")))
}

#[cfg(test)]
mod tests {
    use reconcile_client::wire::identity::ResourceKey;
    use serde_json::json;

    use super::{parse_apply_result, parse_key};
    use crate::transport::ApplyResult;

    fn key(kind: &str, name: &str) -> ResourceKey {
        ResourceKey {
            api_version: String::from("example.test/v1"),
            kind: kind.to_owned(),
            name: name.to_owned(),
        }
    }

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
        let key = parse_key(&value, "invalid delete response").unwrap();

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
            .map(|case| {
                parse_key(&case.0, "invalid delete response")
                    .unwrap_err()
                    .to_string()
            })
            .collect::<Vec<_>>();

        // ASSERT
        for (case, error) in cases.iter().zip(errors.iter()) {
            assert!(error.contains("invalid delete response"), "{error}");
            assert!(error.contains(case.1), "{error}");
        }
    }

    #[test]
    fn parses_apply_lists_in_response_order() {
        // ARRANGE
        let response = json!({
            "created": [
                { "api_version": "example.test/v1", "kind": "Widget", "name": "a" },
                { "api_version": "example.test/v1", "kind": "Widget", "name": "b" },
            ],
            "updated": [
                { "api_version": "example.test/v1", "kind": "Gadget", "name": "c" },
            ],
            "deleted": [
                { "api_version": "example.test/v1", "kind": "Widget", "name": "d" },
            ],
            "resource_version": 4_u64,
        });

        // ACT
        let result = parse_apply_result(&response).unwrap();

        // ASSERT
        assert_eq!(
            result,
            ApplyResult {
                created: vec![key("Widget", "a"), key("Widget", "b")],
                updated: vec![key("Gadget", "c")],
                deleted: vec![key("Widget", "d")],
                resource_version: 4,
            }
        );
    }

    #[test]
    fn apply_response_allows_empty_change_lists() {
        // ARRANGE
        let response = json!({
            "created": [],
            "updated": [],
            "deleted": [],
            "resource_version": 0_u64,
        });

        // ACT
        let result = parse_apply_result(&response).unwrap();

        // ASSERT
        assert_eq!(
            result,
            ApplyResult {
                created: Vec::new(),
                updated: Vec::new(),
                deleted: Vec::new(),
                resource_version: 0,
            }
        );
    }

    #[test]
    fn rejects_missing_or_non_array_change_lists() {
        // ARRANGE
        let cases = [
            (json!({}), "created"),
            (json!({"created": [], "updated": {}}), "updated"),
            (
                json!({"created": [], "updated": [], "deleted": "none"}),
                "deleted",
            ),
        ];

        // ACT
        let errors = cases
            .iter()
            .map(|case| parse_apply_result(&case.0).unwrap_err().to_string())
            .collect::<Vec<_>>();

        // ASSERT
        for (case, error) in cases.iter().zip(errors.iter()) {
            assert!(error.contains("invalid apply response"), "{error}");
            assert!(
                error.contains(&format!("'{}' must be an array", case.1)),
                "{error}"
            );
        }
    }

    #[test]
    fn rejects_entries_missing_key_fields() {
        // ARRANGE
        let missing_kind = json!({
            "created": [{ "api_version": "example.test/v1", "name": "a" }],
            "updated": [],
            "deleted": [],
            "resource_version": 1_u64,
        });
        let missing_name = json!({
            "created": [],
            "updated": [{ "api_version": "example.test/v1", "kind": "Widget" }],
            "deleted": [],
            "resource_version": 1_u64,
        });
        let missing_version = json!({
            "created": [],
            "updated": [],
            "deleted": [],
        });

        // ACT
        let kind_error = parse_apply_result(&missing_kind).unwrap_err().to_string();
        let name_error = parse_apply_result(&missing_name).unwrap_err().to_string();
        let version_error = parse_apply_result(&missing_version)
            .unwrap_err()
            .to_string();

        // ASSERT
        assert!(
            kind_error.contains("invalid apply response"),
            "{kind_error}"
        );
        assert!(kind_error.contains("missing kind"), "{kind_error}");
        assert!(
            name_error.contains("invalid apply response"),
            "{name_error}"
        );
        assert!(name_error.contains("missing name"), "{name_error}");
        assert!(
            version_error.contains("invalid apply response: invalid resource_version"),
            "{version_error}"
        );
    }
}
