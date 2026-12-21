//! Single snapshot entry field parsing and structural validation.

use reconcile_core::meta::{Generation, Meta, ResourceVersion, Timestamp, Uid};
use reconcile_core::name::Name;
use serde_json::{Map, Value};

use super::invalid;
use crate::failure::StoreError;

const ENTRY_FIELDS: [&str; 13] = [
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

pub(super) struct Record {
    pub(super) context: String,
    pub(super) api_version: String,
    pub(super) kind: String,
    pub(super) name: Name,
    pub(super) meta: Meta,
    pub(super) spec: Value,
    pub(super) status: Option<Value>,
}

pub(super) fn parse(value: &Value, index: usize) -> Result<Record, StoreError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid(&format!("resource[{index}]"), "expected an object"))?;
    let context = identity(object, index);
    for key in object.keys() {
        if !ENTRY_FIELDS.contains(&key.as_str()) {
            return Err(invalid(&context, format!("unknown field `{key}`")));
        }
    }
    let api_version = required_string(object, &context, "api_version")?;
    if api_version.is_empty() {
        return Err(invalid(
            &context,
            "field `api_version` must be a non-empty string",
        ));
    }
    let kind = required_string(object, &context, "kind")?;
    if kind.is_empty() {
        return Err(invalid(&context, "field `kind` must be a non-empty string"));
    }
    let name_text = required_string(object, &context, "name")?;
    let name = Name::new(&name_text).map_err(|error| invalid(&context, error.to_string()))?;
    let uid = Uid::new(required_u64(object, &context, "uid")?);
    let generation = Generation::new(required_u64(object, &context, "generation")?);
    if generation.get() == 0 {
        return Err(invalid(&context, "field `generation` must be at least 1"));
    }
    let resource_version =
        ResourceVersion::new(required_u64(object, &context, "resource_version")?);
    let observed_generation =
        Generation::new(required_u64(object, &context, "observed_generation")?);
    if observed_generation > generation {
        return Err(invalid(
            &context,
            "field `observed_generation` must not exceed generation",
        ));
    }
    let deletion_timestamp =
        optional_u64(object, &context, "deletion_timestamp")?.map(Timestamp::new);
    let finalizers = super::finalizers::parse(object, &context)?;
    if deletion_timestamp.is_some() && finalizers.is_empty() {
        return Err(invalid(
            &context,
            "field `deletion_timestamp` requires finalizers",
        ));
    }
    let created_at = Timestamp::new(required_u64(object, &context, "created_at")?);
    let updated_at = Timestamp::new(required_u64(object, &context, "updated_at")?);
    let spec = object
        .get("spec")
        .ok_or_else(|| invalid(&context, "missing field `spec`"))?;
    if !spec.is_object() {
        return Err(invalid(&context, "field `spec` must be an object"));
    }
    let status = match object.get("status") {
        None => None,
        Some(value) if value.is_object() => Some(value.clone()),
        Some(_) => return Err(invalid(&context, "field `status` must be an object")),
    };
    let meta = Meta {
        uid,
        generation,
        resource_version,
        observed_generation,
        deletion_timestamp,
        finalizers,
        created_at,
        updated_at,
    };

    Ok(Record {
        context,
        api_version,
        kind,
        name,
        meta,
        spec: spec.clone(),
        status,
    })
}

fn identity(object: &Map<String, Value>, index: usize) -> String {
    let api_version = object.get("api_version").and_then(Value::as_str);
    let kind = object.get("kind").and_then(Value::as_str);
    let name = object.get("name").and_then(Value::as_str);

    match (api_version, kind, name) {
        (Some(api_version), Some(kind), Some(name))
            if !api_version.is_empty() && !kind.is_empty() && !name.is_empty() =>
        {
            format!("{api_version}/{kind} {name}")
        }
        _ => format!("resource[{index}]"),
    }
}

fn required_string(
    object: &Map<String, Value>,
    context: &str,
    key: &str,
) -> Result<String, StoreError> {
    let value = object
        .get(key)
        .ok_or_else(|| invalid(context, format!("missing field `{key}`")))?;
    let text = value
        .as_str()
        .ok_or_else(|| invalid(context, format!("field `{key}` must be a string")))?;

    Ok(String::from(text))
}

fn required_u64(object: &Map<String, Value>, context: &str, key: &str) -> Result<u64, StoreError> {
    optional_u64(object, context, key)?
        .ok_or_else(|| invalid(context, format!("missing field `{key}`")))
}

fn optional_u64(
    object: &Map<String, Value>,
    context: &str,
    key: &str,
) -> Result<Option<u64>, StoreError> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    let number = value.as_u64().ok_or_else(|| {
        invalid(
            context,
            format!("field `{key}` must be an unsigned integer"),
        )
    })?;

    Ok(Some(number))
}
