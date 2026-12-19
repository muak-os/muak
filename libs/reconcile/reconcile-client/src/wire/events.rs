//! Typed NDJSON watch event parsing and streaming.

use reconcile_api_unix::client::LineStream;
use serde_json::Value;

use crate::failure::ClientError;
use crate::wire::object::Resource;

/// One typed event from a watch stream.
#[derive(Clone, Debug, PartialEq)]
pub enum WatchEvent {
    /// A resource entered the watched stream or snapshot.
    Added(Resource),
    /// A watched resource changed.
    Modified(Resource),
    /// A watched resource was deleted.
    Deleted(Resource),
    /// A bookmark advanced the known resource version.
    Bookmark {
        /// Resource version carried by the bookmark.
        resource_version: u64,
    },
    /// The stream requires a fresh list resync.
    Resync,
}

impl WatchEvent {
    /// Parses one NDJSON watch event object.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Decode`] when the event type, event field, or resource payload is
    /// malformed.
    pub fn parse(value: Value) -> Result<Self, ClientError> {
        let Value::Object(mut object) = value else {
            return Err(ClientError::decode("watch event must be a JSON object"));
        };
        let event_type = object
            .get("type")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| ClientError::decode("watch event missing string field `type`"))?;

        match event_type.as_str() {
            "added" => Ok(Self::Added(resource_event(object.remove("resource"))?)),
            "modified" => Ok(Self::Modified(resource_event(object.remove("resource"))?)),
            "deleted" => Ok(Self::Deleted(resource_event(object.remove("resource"))?)),
            "bookmark" => Ok(Self::Bookmark {
                resource_version: bookmark_version(object.remove("resource_version"))?,
            }),
            "resync" => Ok(Self::Resync),
            other => Err(ClientError::decode(format!(
                "unknown watch event type `{other}`"
            ))),
        }
    }
}

/// Typed NDJSON watch stream over an open line stream.
pub struct WatchStream {
    lines: LineStream,
}

impl WatchStream {
    /// Reads and parses the next non-empty watch event, returning `None` at end of stream.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Io`] on stream transport failures, [`ClientError::Json`] when a
    /// line is not valid JSON, and [`ClientError::Decode`] when the event shape is invalid.
    pub async fn next_event(&mut self) -> Result<Option<WatchEvent>, ClientError> {
        let Some(line) = self.next_non_empty_line().await? else {
            return Ok(None);
        };
        let value = serde_json::from_str::<Value>(&line)?;

        WatchEvent::parse(value).map(Some)
    }

    /// Wraps an open line stream with typed watch event parsing.
    #[must_use = "creates a typed watch stream"]
    pub(crate) const fn new(lines: LineStream) -> Self {
        Self { lines }
    }

    async fn next_non_empty_line(&mut self) -> Result<Option<String>, ClientError> {
        let mut line = self.lines.next_line().await?;
        while line.as_deref().is_some_and(|text| text.trim().is_empty()) {
            line = self.lines.next_line().await?;
        }

        Ok(line)
    }
}

fn resource_event(value: Option<Value>) -> Result<Resource, ClientError> {
    let value =
        value.ok_or_else(|| ClientError::decode("resource event missing `resource` field"))?;

    Resource::parse(value)
}

fn bookmark_version(value: Option<Value>) -> Result<u64, ClientError> {
    value
        .and_then(|value| value.as_u64())
        .ok_or_else(|| ClientError::decode("bookmark event missing integer `resource_version`"))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::WatchEvent;
    use crate::failure::ClientError;
    use crate::wire::object::Resource;

    fn resource(name: &str) -> Value {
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

    #[test]
    fn parses_resource_bookmark_and_resync_events() {
        // ARRANGE
        let parsed = Resource::parse(resource("a")).unwrap();
        let added = json!({"type": "added", "resource": resource("a")});
        let modified = json!({"type": "modified", "resource": resource("a")});
        let deleted = json!({"type": "deleted", "resource": resource("a")});
        let bookmark = json!({"type": "bookmark", "resource_version": 9_u64});
        let resync = json!({"type": "resync"});

        // ACT
        let added = WatchEvent::parse(added).unwrap();
        let modified = WatchEvent::parse(modified).unwrap();
        let deleted = WatchEvent::parse(deleted).unwrap();
        let bookmark = WatchEvent::parse(bookmark).unwrap();
        let resync = WatchEvent::parse(resync).unwrap();

        // ASSERT
        assert_eq!(added, WatchEvent::Added(parsed.clone()));
        assert_eq!(modified, WatchEvent::Modified(parsed.clone()));
        assert_eq!(deleted, WatchEvent::Deleted(parsed));
        assert_eq!(
            bookmark,
            WatchEvent::Bookmark {
                resource_version: 9
            }
        );
        assert_eq!(resync, WatchEvent::Resync);
    }

    #[test]
    fn rejects_unknown_and_malformed_events() {
        // ARRANGE
        let unknown = json!({"type": "gone"});
        let missing_type = json!({});
        let missing_resource = json!({"type": "added"});
        let missing_version = json!({"type": "bookmark"});
        let bad_resource = json!({"type": "added", "resource": {}});
        let not_object = json!([]);

        // ACT
        let unknown_error = WatchEvent::parse(unknown).unwrap_err();
        let type_error = WatchEvent::parse(missing_type).unwrap_err();
        let resource_error = WatchEvent::parse(missing_resource).unwrap_err();
        let version_error = WatchEvent::parse(missing_version).unwrap_err();
        let payload_error = WatchEvent::parse(bad_resource).unwrap_err();
        let object_error = WatchEvent::parse(not_object).unwrap_err();

        // ASSERT
        assert!(
            matches!(unknown_error, ClientError::Decode(ref message) if message.contains("gone"))
        );
        assert!(
            matches!(type_error, ClientError::Decode(ref message) if message.contains("string field `type`"))
        );
        assert!(
            matches!(resource_error, ClientError::Decode(ref message) if message.contains("resource"))
        );
        assert!(
            matches!(version_error, ClientError::Decode(ref message) if message.contains("resource_version"))
        );
        assert!(
            matches!(payload_error, ClientError::Decode(ref message) if message.contains("api_version"))
        );
        assert!(
            matches!(object_error, ClientError::Decode(ref message) if message.contains("JSON object"))
        );
    }
}
