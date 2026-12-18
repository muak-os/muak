//! Snapshot resource entry validation.

use reconcile_core::name::Name;
use serde_json::{Map, Value};

use super::field::{
    join_path, reject_unknown, required_counter, required_nonempty_string, required_object,
    validate_counter,
};
use crate::failure::CodecError;

const MAX_FINALIZERS: usize = 8;
const ENTRY_KEYS: &[&str] = &[
    "api_version",
    "kind",
    "name",
    "uid",
    "generation",
    "resource_version",
    "observed_generation",
    "deletion_timestamp",
    "finalizers",
    "created_at",
    "updated_at",
    "spec",
    "status",
];

pub(super) fn validate(
    value: &Value,
    index: usize,
    snapshot_version: u64,
) -> Result<u64, CodecError> {
    let base = format!("resource[{index}]");
    let Some(object) = value.as_object() else {
        return Err(CodecError::at(&base, "resource entry must be a table"));
    };
    reject_unknown(object, ENTRY_KEYS, &base)?;
    required_nonempty_string(object, "api_version", &base)?;
    required_nonempty_string(object, "kind", &base)?;
    let name = required_nonempty_string(object, "name", &base)?;
    Name::validate(name)
        .map_err(|error| CodecError::at(&join_path(&base, "name"), error.to_string()))?;
    let uid = required_counter(object, "uid", &base)?;
    let generation = required_counter(object, "generation", &base)?;
    if generation == 0 {
        return Err(CodecError::at(
            &join_path(&base, "generation"),
            "must be at least 1",
        ));
    }
    let resource_version = required_counter(object, "resource_version", &base)?;
    if resource_version > snapshot_version {
        return Err(CodecError::at(
            &join_path(&base, "resource_version"),
            format!("must not exceed snapshot resource_version `{snapshot_version}`"),
        ));
    }
    let observed_generation = required_counter(object, "observed_generation", &base)?;
    if observed_generation > generation {
        return Err(CodecError::at(
            &join_path(&base, "observed_generation"),
            format!("must not exceed generation `{generation}`"),
        ));
    }
    let deletion_path = join_path(&base, "deletion_timestamp");
    let has_deletion = match object.get("deletion_timestamp") {
        Some(raw) => {
            validate_counter(raw, &deletion_path)?;
            true
        }
        None => false,
    };
    let finalizers = validate_finalizers(object, &base)?;
    if has_deletion && finalizers == 0 {
        return Err(CodecError::at(
            &deletion_path,
            "cannot be set when finalizers are empty",
        ));
    }
    required_counter(object, "created_at", &base)?;
    required_counter(object, "updated_at", &base)?;
    required_object(object, "spec", &base)?;
    if let Some(raw) = object.get("status")
        && raw.as_object().is_none()
    {
        return Err(CodecError::at(
            &join_path(&base, "status"),
            "expected an object",
        ));
    }

    Ok(uid)
}

fn validate_finalizers(object: &Map<String, Value>, base: &str) -> Result<usize, CodecError> {
    let path = format!("{base}.finalizers");
    let Some(raw) = object.get("finalizers") else {
        return Err(CodecError::at(&path, "missing field"));
    };
    let Some(items) = raw.as_array() else {
        return Err(CodecError::at(&path, "expected an array"));
    };
    if items.len() > MAX_FINALIZERS {
        return Err(CodecError::at(
            &path,
            format!("must contain at most {MAX_FINALIZERS} finalizers"),
        ));
    }
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let Some(text) = item.as_str() else {
            return Err(CodecError::at(&item_path, "expected a string"));
        };
        if text.is_empty() {
            return Err(CodecError::at(&item_path, "must be a non-empty string"));
        }
        if items
            .iter()
            .take(index)
            .any(|prior| prior.as_str() == Some(text))
        {
            return Err(CodecError::at(
                &item_path,
                format!("duplicate finalizer `{text}`"),
            ));
        }
    }

    Ok(items.len())
}
