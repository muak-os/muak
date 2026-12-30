//! Parsed response shapes for apply, list, delete, and write calls.

use alloc::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::error::WireError;
use crate::wire::identity::ResourceKey;
use crate::wire::object::Resource;

/// Parsed response of one apply call.
#[derive(Clone, Debug, PartialEq)]
pub struct ApplyResult {
    /// Resources created by the apply.
    pub created: Vec<ResourceKey>,
    /// Resources updated by the apply.
    pub updated: Vec<ResourceKey>,
    /// Resources deleted by the apply.
    pub deleted: Vec<ResourceKey>,
    /// Resource version produced by the apply.
    pub resource_version: u64,
}

/// One parsed list page.
#[derive(Clone, Debug, PartialEq)]
pub struct ListPage {
    /// Resources returned on this page.
    pub items: Vec<Resource>,
    /// Snapshot global resource version returned by the server.
    pub resource_version: u64,
    /// Token used to request the next page when more items remain.
    pub continue_token: Option<String>,
}

/// Complete list snapshot collected across all pages.
#[derive(Clone, Debug, PartialEq)]
pub struct ListSnapshot {
    /// All listed resources keyed by full identity.
    pub items: BTreeMap<ResourceKey, Resource>,
    /// Snapshot cursor from the earliest page version so paging-time events replay.
    pub resource_version: u64,
}

impl ListSnapshot {
    /// Consumes the snapshot and returns its resources in key order.
    #[must_use = "returns the snapshot resources"]
    pub fn into_resources(self) -> Vec<Resource> {
        self.items.into_values().collect()
    }
}

#[derive(Deserialize)]
struct PageBody {
    items: Vec<Value>,
    resource_version: u64,
}

/// Parses an apply response payload.
///
/// # Errors
///
/// Returns [`WireError::Decode`] when change lists, resource keys, or the resource version are
/// missing or malformed.
pub fn parse_apply_result(value: &Value) -> Result<ApplyResult, WireError> {
    let object = value
        .as_object()
        .ok_or_else(|| WireError::decode("invalid apply response: expected a JSON object"))?;
    let created = apply_keys(object, "created")?;
    let updated = apply_keys(object, "updated")?;
    let deleted = apply_keys(object, "deleted")?;
    let resource_version = object
        .get("resource_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| WireError::decode("invalid apply response: invalid resource_version"))?;

    Ok(ApplyResult {
        created,
        updated,
        deleted,
        resource_version,
    })
}

/// Parses one list page payload.
///
/// # Errors
///
/// Returns [`WireError::Decode`] when the page object, continue token, items, resource version, or
/// listed resource is missing or malformed.
pub fn parse_list_page(value: &Value) -> Result<ListPage, WireError> {
    let object = value
        .as_object()
        .ok_or_else(|| WireError::decode("list response must be a JSON object"))?;
    let continue_token = parse_continue(object)?;
    let body = PageBody::deserialize(value)
        .map_err(|error| WireError::decode(format!("list response: {error}")))?;
    let items = body
        .items
        .into_iter()
        .map(Resource::parse)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ListPage {
        items,
        resource_version: body.resource_version,
        continue_token,
    })
}

/// Parses a resource key object with caller-supplied context in error messages.
///
/// # Errors
///
/// Returns [`WireError::Decode`] when the value is not an object or lacks string identity fields.
pub fn parse_resource_key(value: &Value, context: &str) -> Result<ResourceKey, WireError> {
    let object = value
        .as_object()
        .ok_or_else(|| WireError::decode(format!("{context}: expected a JSON object")))?;

    Ok(ResourceKey {
        api_version: key_field(object, "api_version", context)?,
        kind: key_field(object, "kind", context)?,
        name: key_field(object, "name", context)?,
    })
}

/// Parses the integer `resource_version` field from a write response.
///
/// # Errors
///
/// Returns [`WireError::Decode`] when `resource_version` is missing or not an unsigned integer.
pub fn parse_resource_version(value: &Value) -> Result<u64, WireError> {
    value
        .get("resource_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| WireError::decode("response missing integer field `resource_version`"))
}

fn parse_continue(object: &Map<String, Value>) -> Result<Option<String>, WireError> {
    let Some(value) = object.get("continue") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    if let Some(token) = value.as_str() {
        return Ok(Some(token.to_owned()));
    }

    Err(WireError::decode(
        "list response field `continue` must be a string or null",
    ))
}

fn apply_keys(object: &Map<String, Value>, field: &str) -> Result<Vec<ResourceKey>, WireError> {
    let entries = object.get(field).and_then(Value::as_array).ok_or_else(|| {
        WireError::decode(format!(
            "invalid apply response: '{field}' must be an array"
        ))
    })?;

    entries
        .iter()
        .map(|entry| parse_resource_key(entry, "invalid apply response"))
        .collect()
}

fn key_field(object: &Map<String, Value>, field: &str, context: &str) -> Result<String, WireError> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| WireError::decode(format!("{context}: missing {field}")))
}

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeMap;

    use serde_json::{Value, json};

    use super::{
        ApplyResult, ListPage, ListSnapshot, parse_apply_result, parse_list_page,
        parse_resource_key, parse_resource_version,
    };
    use crate::error::WireError;
    use crate::wire::identity::ResourceKey;
    use crate::wire::object::Resource;

    fn resource_value(name: &str) -> Value {
        json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": name,
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {}
        })
    }

    fn key(kind: &str, name: &str) -> ResourceKey {
        ResourceKey {
            api_version: String::from("example.test/v1"),
            kind: kind.to_owned(),
            name: name.to_owned(),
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
    fn rejects_missing_or_non_array_apply_lists() {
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
    fn rejects_apply_entries_missing_key_fields_and_version() {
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
        let not_object = json!([]);

        // ACT
        let kind_error = parse_apply_result(&missing_kind).unwrap_err().to_string();
        let name_error = parse_apply_result(&missing_name).unwrap_err().to_string();
        let version_error = parse_apply_result(&missing_version)
            .unwrap_err()
            .to_string();
        let object_error = parse_apply_result(&not_object).unwrap_err().to_string();

        // ASSERT
        assert!(kind_error.contains("missing kind"), "{kind_error}");
        assert!(name_error.contains("missing name"), "{name_error}");
        assert!(
            version_error.contains("invalid apply response: invalid resource_version"),
            "{version_error}"
        );
        assert!(
            object_error.contains("expected a JSON object"),
            "{object_error}"
        );
    }

    #[test]
    fn parses_page_with_continue_token_null_and_absent() {
        // ARRANGE
        let token = json!({
            "items": [resource_value("a")],
            "resource_version": 2_u64,
            "continue": "a",
        });
        let null_token = json!({
            "items": [],
            "resource_version": 3_u64,
            "continue": null,
        });
        let absent_token = json!({
            "items": [],
            "resource_version": 4_u64,
        });

        // ACT
        let token_page = parse_list_page(&token).unwrap();
        let null_page = parse_list_page(&null_token).unwrap();
        let absent_page = parse_list_page(&absent_token).unwrap();

        // ASSERT
        assert_eq!(token_page.items.len(), 1);
        assert_eq!(token_page.items[0].name(), "a");
        assert_eq!(token_page.resource_version, 2);
        assert_eq!(token_page.continue_token.as_deref(), Some("a"));
        assert_eq!(
            null_page,
            ListPage {
                items: Vec::new(),
                resource_version: 3,
                continue_token: None,
            }
        );
        assert_eq!(
            absent_page,
            ListPage {
                items: Vec::new(),
                resource_version: 4,
                continue_token: None,
            }
        );
    }

    #[test]
    fn rejects_malformed_list_pages() {
        // ARRANGE
        let missing_items = json!({"resource_version": 1_u64});
        let bad_continue = json!({
            "items": [],
            "resource_version": 1_u64,
            "continue": 5_u64,
        });
        let bad_version = json!({"items": [], "resource_version": "1"});
        let bad_item = json!({
            "items": [{}],
            "resource_version": 1_u64,
        });
        let not_object = json!([]);

        // ACT
        let items_error = parse_list_page(&missing_items).unwrap_err();
        let continue_error = parse_list_page(&bad_continue).unwrap_err();
        let version_error = parse_list_page(&bad_version).unwrap_err();
        let item_error = parse_list_page(&bad_item).unwrap_err();
        let object_error = parse_list_page(&not_object).unwrap_err();

        // ASSERT
        assert!(matches!(&items_error, WireError::Decode(message) if message.contains("items")));
        assert!(
            matches!(&continue_error, WireError::Decode(message) if message.contains("continue"))
        );
        assert!(
            matches!(&version_error, WireError::Decode(message) if message.contains("list response"))
        );
        assert!(
            matches!(&item_error, WireError::Decode(message) if message.contains("api_version"))
        );
        assert!(
            matches!(&object_error, WireError::Decode(message) if message.contains("JSON object"))
        );
    }

    #[test]
    fn parses_key_fields_and_rejects_bad_shapes() {
        // ARRANGE
        let value = json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": "one",
            "resource_version": 3_u64,
        });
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
        let key = parse_resource_key(&value, "invalid delete response").unwrap();
        let errors = cases
            .iter()
            .map(|case| {
                parse_resource_key(&case.0, "invalid delete response")
                    .unwrap_err()
                    .to_string()
            })
            .collect::<Vec<_>>();

        // ASSERT
        assert_eq!(key.api_version, "example.test/v1");
        assert_eq!(key.kind, "Widget");
        assert_eq!(key.name, "one");
        for (case, error) in cases.iter().zip(errors.iter()) {
            assert!(error.contains("invalid delete response"), "{error}");
            assert!(error.contains(case.1), "{error}");
        }
    }

    #[test]
    fn parses_resource_version_and_rejects_invalid_values() {
        // ARRANGE
        let ok = json!({"resource_version": 7_u64});
        let missing = json!({});
        let string = json!({"resource_version": "7"});
        let negative = json!({"resource_version": -1_i32});

        // ACT
        let version = parse_resource_version(&ok).unwrap();
        let errors = [&missing, &string, &negative]
            .map(|value| parse_resource_version(value).unwrap_err().to_string());

        // ASSERT
        assert_eq!(version, 7);
        for error in errors {
            assert!(
                error.contains("response missing integer field `resource_version`"),
                "{error}"
            );
        }
    }

    #[test]
    fn snapshot_into_resources_returns_resources_in_key_order() {
        // ARRANGE
        let mut items = BTreeMap::new();
        items.insert(
            key("Widget", "b"),
            Resource::parse(resource_value("b")).unwrap(),
        );
        items.insert(
            key("Widget", "a"),
            Resource::parse(resource_value("a")).unwrap(),
        );
        let snapshot = ListSnapshot {
            items,
            resource_version: 2,
        };

        // ACT
        let resources = snapshot.into_resources();

        // ASSERT
        assert_eq!(
            resources.iter().map(Resource::name).collect::<Vec<_>>(),
            ["a", "b"]
        );
    }
}
