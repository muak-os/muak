//! NDJSON watch event parsing for generic wire resources.

use serde_json::Value;

use crate::failure::RuntimeError;
use crate::wire::object::Resource;

#[derive(Debug)]
pub(super) enum WireEvent {
    Resource {
        change: ResourceChange,
        resource: Resource,
    },
    Bookmark {
        resource_version: u64,
    },
    Resync,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum ResourceChange {
    Added,
    Modified,
    Deleted,
}

pub(super) fn wire_event(value: Value) -> Result<WireEvent, RuntimeError> {
    let Value::Object(mut object) = value else {
        return Err(RuntimeError::decode("watch event must be a JSON object"));
    };
    let event_type = object
        .get("type")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| RuntimeError::decode("watch event missing string field `type`"))?;

    match event_type.as_str() {
        "added" => resource_event(object.remove("resource"), ResourceChange::Added),
        "modified" => resource_event(object.remove("resource"), ResourceChange::Modified),
        "deleted" => resource_event(object.remove("resource"), ResourceChange::Deleted),
        "bookmark" => bookmark_event(object.remove("resource_version")),
        "resync" => Ok(WireEvent::Resync),
        other => Err(RuntimeError::decode(format!(
            "unknown watch event type `{other}`"
        ))),
    }
}

fn resource_event(value: Option<Value>, change: ResourceChange) -> Result<WireEvent, RuntimeError> {
    let value =
        value.ok_or_else(|| RuntimeError::decode("resource event missing `resource` field"))?;
    let resource = Resource::parse(value)?;

    Ok(WireEvent::Resource { change, resource })
}

fn bookmark_event(value: Option<Value>) -> Result<WireEvent, RuntimeError> {
    let resource_version = value
        .and_then(|value| value.as_u64())
        .ok_or_else(|| RuntimeError::decode("bookmark event missing integer `resource_version`"))?;

    Ok(WireEvent::Bookmark { resource_version })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ResourceChange, WireEvent, wire_event};

    fn resource() -> serde_json::Value {
        json!({
            "api_version": "example.test/v1",
            "kind": "Widget",
            "name": "a",
            "uid": 1_u64,
            "generation": 1_u64,
            "resource_version": 2_u64,
            "observed_generation": 0_u64,
            "finalizers": [],
            "spec": {}
        })
    }

    #[test]
    fn parses_resource_bookmark_and_resync_events() {
        // ARRANGE
        let added = json!({"type": "added", "resource": resource()});
        let modified = json!({"type": "modified", "resource": resource()});
        let deleted = json!({"type": "deleted", "resource": resource()});
        let bookmark = json!({"type": "bookmark", "resource_version": 9_u64});
        let resync = json!({"type": "resync"});

        // ACT
        let added = wire_event(added).unwrap();
        let modified = wire_event(modified).unwrap();
        let deleted = wire_event(deleted).unwrap();
        let bookmark = wire_event(bookmark).unwrap();
        let resync = wire_event(resync).unwrap();

        // ASSERT
        assert!(matches!(
            added,
            WireEvent::Resource {
                change: ResourceChange::Added,
                ..
            }
        ));
        assert!(matches!(
            modified,
            WireEvent::Resource {
                change: ResourceChange::Modified,
                ..
            }
        ));
        assert!(matches!(
            deleted,
            WireEvent::Resource {
                change: ResourceChange::Deleted,
                ..
            }
        ));
        assert!(matches!(
            bookmark,
            WireEvent::Bookmark {
                resource_version: 9
            }
        ));
        assert!(matches!(resync, WireEvent::Resync));
    }

    #[test]
    fn rejects_unknown_and_malformed_events() {
        // ARRANGE
        let unknown = json!({"type": "gone"});
        let missing_resource = json!({"type": "added"});
        let missing_version = json!({"type": "bookmark"});
        let not_object = json!([]);

        // ACT
        let unknown_error = wire_event(unknown).unwrap_err();
        let resource_error = wire_event(missing_resource).unwrap_err();
        let version_error = wire_event(missing_version).unwrap_err();
        let object_error = wire_event(not_object).unwrap_err();

        // ASSERT
        assert!(unknown_error.to_string().contains("gone"));
        assert!(resource_error.to_string().contains("resource"));
        assert!(version_error.to_string().contains("resource_version"));
        assert!(object_error.to_string().contains("JSON object"));
    }
}
