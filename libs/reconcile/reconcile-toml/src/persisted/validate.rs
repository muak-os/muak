//! Snapshot document structural and invariant validation.

use serde_json::{Map, Value};

use super::entry;
use super::field::{reject_unknown, required_counter, required_string};
use crate::failure::CodecError;
use crate::persisted::SNAPSHOT_API_VERSION;

const TOP_KEYS: &[&str] = &["api_version", "resource_version", "next_uid", "resource"];

pub(super) fn snapshot(value: &Value) -> Result<(), CodecError> {
    let Some(object) = value.as_object() else {
        return Err(CodecError::at("", "snapshot document must be an object"));
    };
    reject_unknown(object, TOP_KEYS, "")?;
    let api_version = required_string(object, "api_version", "")?;
    if api_version != SNAPSHOT_API_VERSION {
        return Err(CodecError::at(
            "api_version",
            format!("expected `{SNAPSHOT_API_VERSION}`"),
        ));
    }
    let resource_version = required_counter(object, "resource_version", "")?;
    let next_uid = required_counter(object, "next_uid", "")?;
    if let Some(max) = resources(object, resource_version)?
        && next_uid <= max
    {
        return Err(CodecError::at(
            "next_uid",
            format!("must be greater than the maximum resource uid `{max}`"),
        ));
    }

    Ok(())
}

fn resources(
    object: &Map<String, Value>,
    resource_version: u64,
) -> Result<Option<u64>, CodecError> {
    let Some(resources) = object.get("resource") else {
        return Ok(None);
    };
    let Some(items) = resources.as_array() else {
        return Err(CodecError::at("resource", "expected an array of tables"));
    };
    let mut uids = Vec::new();
    let mut max_uid: Option<u64> = None;
    for (index, item) in items.iter().enumerate() {
        let uid = entry::validate(item, index, resource_version)?;
        if uids.contains(&uid) {
            return Err(CodecError::at(
                &format!("resource[{index}].uid"),
                format!("duplicate uid `{uid}`"),
            ));
        }
        uids.push(uid);
        max_uid = Some(max_uid.map_or(uid, |max| max.max(uid)));
    }

    Ok(max_uid)
}
