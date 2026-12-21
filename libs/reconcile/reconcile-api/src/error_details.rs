//! JSON `details` builders for invalid and conflict error envelopes.

use reconcile_core::failure::{ValidationError, ValidationErrors};
use reconcile_core::meta::{ResourceVersion, Uid};
use serde_json::{Map, Value};

/// Builds the `details` object of an invalid document envelope.
pub(crate) fn invalid(document: Option<&str>, errors: &ValidationErrors) -> Value {
    let mut details = Map::new();
    if let Some(document) = document {
        details.insert(
            String::from("document"),
            Value::String(String::from(document)),
        );
    }
    let list = errors.iter().map(error_entry).collect();
    details.insert(String::from("errors"), Value::Array(list));

    Value::Object(details)
}

/// Builds the `details` object of a write conflict envelope.
pub(crate) fn conflict(uid: Uid, resource_version: ResourceVersion) -> Value {
    let mut details = Map::new();
    details.insert(String::from("uid"), Value::from(uid.get()));
    details.insert(
        String::from("resource_version"),
        Value::from(resource_version.get()),
    );

    Value::Object(details)
}

fn error_entry(error: &ValidationError) -> Value {
    let mut entry = Map::new();
    entry.insert(
        String::from("field"),
        Value::String(String::from(error.field.as_str())),
    );
    entry.insert(
        String::from("reason"),
        Value::String(String::from(error.reason.as_str())),
    );

    Value::Object(entry)
}
