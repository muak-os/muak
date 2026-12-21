//! Conversions from API identity values to protobuf keys.

use serde_json::Value;
use tonic::Status;

use crate::proto::reconcile::{ApplyResourcesResponse, DeleteResourceResponse, ResourceKey};

/// Builds an apply response from the API result value.
pub(crate) fn apply_response(value: &Value) -> Result<ApplyResourcesResponse, Status> {
    let created = keys(value.get("created"))?;
    let updated = keys(value.get("updated"))?;
    let deleted = keys(value.get("deleted"))?;
    let resource_version = value
        .get("resource_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| malformed("apply response resource_version"))?;

    Ok(ApplyResourcesResponse {
        created,
        updated,
        deleted,
        resource_version,
    })
}

/// Builds a delete response from the API identity value.
pub(crate) fn delete_response(value: &Value) -> Result<DeleteResourceResponse, Status> {
    Ok(DeleteResourceResponse {
        key: Some(key(value)?),
    })
}

fn keys(value: Option<&Value>) -> Result<Vec<ResourceKey>, Status> {
    value
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("apply response key list"))?
        .iter()
        .map(key)
        .collect()
}

fn key(value: &Value) -> Result<ResourceKey, Status> {
    let api_version = text(value, "api_version")?;
    let kind = text(value, "kind")?;
    let name = text(value, "name")?;

    Ok(ResourceKey {
        api_version,
        kind,
        name,
    })
}

fn text(value: &Value, field: &str) -> Result<String, Status> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| malformed(field))
}

fn malformed(field: &str) -> Status {
    Status::internal(format!("malformed {field}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{apply_response, delete_response};

    #[test]
    fn apply_response_preserves_key_lists_and_version() {
        // ARRANGE
        let value = json!({
            "created": [
                {"api_version": "example.test/v1", "kind": "Widget", "name": "a"},
                {"api_version": "example.test/v1", "kind": "Widget", "name": "b"}
            ],
            "updated": [{"api_version": "example.test/v1", "kind": "Widget", "name": "c"}],
            "deleted": [],
            "resource_version": 7_u64
        });

        // ACT
        let response = apply_response(&value).unwrap();

        // ASSERT
        assert_eq!(response.resource_version, 7);
        assert_eq!(response.created.len(), 2);
        assert_eq!(response.created[0].name, "a");
        assert_eq!(response.created[1].name, "b");
        assert_eq!(response.updated[0].name, "c");
        assert_eq!(response.deleted.len(), 0);
    }

    #[test]
    fn delete_response_builds_the_identity_key() {
        // ARRANGE
        let value = json!({"api_version": "example.test/v1", "kind": "Widget", "name": "one"});

        // ACT
        let response = delete_response(&value).unwrap();

        // ASSERT
        let key = response.key.unwrap();
        assert_eq!(key.api_version, "example.test/v1");
        assert_eq!(key.kind, "Widget");
        assert_eq!(key.name, "one");
    }

    #[test]
    fn malformed_values_are_internal_errors() {
        // ARRANGE
        let missing_version = json!({"created": [], "updated": [], "deleted": []});
        let missing_name = json!({"api_version": "example.test/v1", "kind": "Widget"});

        // ACT
        let apply = apply_response(&missing_version);
        let delete = delete_response(&missing_name);

        // ASSERT
        assert!(apply.is_err());
        assert!(delete.is_err());
        assert_eq!(apply.unwrap_err().code(), tonic::Code::Internal);
        assert_eq!(delete.unwrap_err().code(), tonic::Code::Internal);
    }
}
