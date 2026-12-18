//! Extension metadata field parsing helpers.

use serde_json::{Map, Value};

use super::{ExtensionMetadata, Role, kind};
use crate::failure::FileError;

const CONTEXT: &str = "extension.toml";
const API_VERSION: &str = "muak.dev/v1";
const ROOT_KEYS: &[&str] = &["api_version", "name", "controller", "executor"];
const ROLE_KEYS: &[&str] = &["name", "binary", "service", "kinds"];

pub(super) fn metadata(value: &Value) -> Result<ExtensionMetadata, FileError> {
    let Some(object) = value.as_object() else {
        return Err(FileError::new(
            CONTEXT,
            "",
            "extension metadata must be a table",
        ));
    };
    reject_unknown(object, ROOT_KEYS, "")?;
    let api_version = required_string(object, "", "api_version")?;
    if api_version != API_VERSION {
        return Err(FileError::new(
            CONTEXT,
            "api_version",
            format!("expected `{API_VERSION}`"),
        ));
    }
    let name = required_nonempty_string(object, "", "name")?;
    let controller = required_role(object, "controller")?;
    let executor = required_role(object, "executor")?;

    Ok(ExtensionMetadata {
        api_version: String::from(api_version),
        name: String::from(name),
        controller,
        executor,
    })
}

fn required_role(object: &Map<String, Value>, field: &str) -> Result<Role, FileError> {
    let raw = required_field(object, "", field)?;
    let Some(table) = raw.as_object() else {
        return Err(FileError::new(CONTEXT, field, "expected a table"));
    };
    reject_unknown(table, ROLE_KEYS, field)?;
    let name = required_nonempty_string(table, field, "name")?;
    let binary = required_nonempty_string(table, field, "binary")?;
    let service = required_nonempty_string(table, field, "service")?;
    let kinds = required_kinds(table, field)?;

    Ok(Role {
        name: String::from(name),
        binary: String::from(binary),
        service: String::from(service),
        kinds,
    })
}

fn required_kinds(object: &Map<String, Value>, base: &str) -> Result<Vec<String>, FileError> {
    let raw = required_field(object, base, "kinds")?;
    let path = field_path(base, "kinds");
    let Some(items) = raw.as_array() else {
        return Err(FileError::new(
            CONTEXT,
            path,
            "expected an array of strings",
        ));
    };
    let mut kinds = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let Some(spec) = item.as_str() else {
            return Err(FileError::new(
                CONTEXT,
                format!("{path}[{index}]"),
                "expected a string",
            ));
        };
        kinds.push(String::from(spec));
    }
    kind::parse_list(&kinds, CONTEXT, &path)?;

    Ok(kinds)
}

fn reject_unknown(
    object: &Map<String, Value>,
    allowed: &[&str],
    base: &str,
) -> Result<(), FileError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(FileError::new(
                CONTEXT,
                field_path(base, key),
                "unknown field",
            ));
        }
    }

    Ok(())
}

fn required_field<'a>(
    object: &'a Map<String, Value>,
    base: &str,
    field: &str,
) -> Result<&'a Value, FileError> {
    let Some(raw) = object.get(field) else {
        return Err(FileError::new(
            CONTEXT,
            field_path(base, field),
            "missing field",
        ));
    };

    Ok(raw)
}

fn required_string<'a>(
    object: &'a Map<String, Value>,
    base: &str,
    field: &str,
) -> Result<&'a str, FileError> {
    let raw = required_field(object, base, field)?;
    let Some(text) = raw.as_str() else {
        return Err(FileError::new(
            CONTEXT,
            field_path(base, field),
            "expected a string",
        ));
    };

    Ok(text)
}

fn required_nonempty_string<'a>(
    object: &'a Map<String, Value>,
    base: &str,
    field: &str,
) -> Result<&'a str, FileError> {
    let text = required_string(object, base, field)?;
    if text.is_empty() {
        return Err(FileError::new(
            CONTEXT,
            field_path(base, field),
            "must be a non-empty string",
        ));
    }

    Ok(text)
}

fn field_path(base: &str, field: &str) -> String {
    if base.is_empty() {
        String::from(field)
    } else {
        format!("{base}.{field}")
    }
}
