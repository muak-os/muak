//! Shared schema object keyword helpers.

use alloc::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::context;
use crate::error::{CodegenError, Location};

/// Returns the object properties map when present.
pub(crate) fn properties_map<'a>(
    kind: &str,
    object: &'a Map<String, Value>,
    location: &Location<'_>,
) -> Result<Option<&'a Map<String, Value>>, CodegenError> {
    let Some(raw) = object.get("properties") else {
        return Ok(None);
    };
    let Some(map) = raw.as_object() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "`properties` must be an object",
        ));
    };

    Ok(Some(map))
}

/// Returns object property entries in canonical key order.
pub(crate) fn property_entries(properties: Option<&Map<String, Value>>) -> Vec<(&String, &Value)> {
    properties.map_or_else(Vec::new, |map| map.iter().collect())
}

/// Returns the object required property names.
pub(crate) fn required_names<'a>(
    kind: &str,
    object: &'a Map<String, Value>,
    location: &Location<'_>,
) -> Result<BTreeSet<&'a str>, CodegenError> {
    let mut required = BTreeSet::new();
    let Some(raw) = object.get("required") else {
        return Ok(required);
    };
    let Some(items) = raw.as_array() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "`required` must be an array of strings",
        ));
    };
    for (index, item) in items.iter().enumerate() {
        let Some(name) = item.as_str() else {
            let path = context::join(location.path, &format!("required[{index}]"));
            let item_location = Location {
                section: location.section,
                path: &path,
            };
            return Err(CodegenError::unsupported(
                kind,
                &item_location,
                "`required` entries must be strings",
            ));
        };
        required.insert(name);
    }

    Ok(required)
}

/// Returns the object additionalProperties flag.
pub(crate) fn additional_flag(
    kind: &str,
    object: &Map<String, Value>,
    location: &Location<'_>,
) -> Result<bool, CodegenError> {
    let Some(raw) = object.get("additionalProperties") else {
        return Ok(false);
    };
    let Some(flag) = raw.as_bool() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "`additionalProperties` must be a boolean",
        ));
    };

    Ok(flag)
}
