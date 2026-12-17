//! Definition document field parsing helpers.

use alloc::string::String;

use crate::conditions;
use crate::failure::DefinitionError;
use crate::meta::Cardinality;
use crate::schema::{Schema, SchemaType};
use crate::value::{Object, Value};

pub(super) const ENTRY_KEYS: &[&str] = &[
    "api_version",
    "kind",
    "plural",
    "singular",
    "short_names",
    "status",
    "conditions",
    "cardinality",
    "name_schema",
    "spec_schema",
    "status_schema",
    "print_columns",
];

pub(super) fn reject_unknown(
    object: &Object,
    allowed: &[&str],
    context: &str,
) -> Result<(), DefinitionError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(DefinitionError::new(context, key.as_str(), "unknown field"));
        }
    }

    Ok(())
}

pub(super) fn required_string<'a>(
    object: &'a Object,
    context: &str,
    field: &str,
) -> Result<&'a str, DefinitionError> {
    let Some(raw) = object.get(field) else {
        return Err(DefinitionError::new(context, field, "missing field"));
    };
    let Some(value) = raw.as_str() else {
        return Err(DefinitionError::new(context, field, "expected a string"));
    };

    Ok(value)
}

pub(super) fn optional_bool(
    object: &Object,
    context: &str,
    field: &str,
    default: bool,
) -> Result<bool, DefinitionError> {
    let Some(raw) = object.get(field) else {
        return Ok(default);
    };
    let Some(value) = raw.as_bool() else {
        return Err(DefinitionError::new(context, field, "expected a boolean"));
    };

    Ok(value)
}

pub(super) fn parse_cardinality(
    object: &Object,
    context: &str,
) -> Result<Cardinality, DefinitionError> {
    let Some(raw) = object.get("cardinality") else {
        return Ok(Cardinality::Many);
    };
    let Some(value) = raw.as_str() else {
        return Err(DefinitionError::new(
            context,
            "cardinality",
            "expected \"many\" or \"single\"",
        ));
    };

    Cardinality::parse(value).ok_or_else(|| {
        DefinitionError::new(
            context,
            "cardinality",
            alloc::format!("unsupported cardinality `{value}`"),
        )
    })
}

pub(super) fn parse_schema(
    raw: &Value,
    field: &str,
    context: &str,
    expected: SchemaType,
) -> Result<Schema, DefinitionError> {
    let schema = Schema::parse(raw).map_err(|error| {
        let path = if error.path.is_empty() {
            String::from(field)
        } else {
            alloc::format!("{field}.{}", error.path)
        };

        DefinitionError::new(context, path, error.message)
    })?;
    if schema.root_kind() != Some(expected) {
        let message = if expected == SchemaType::Object {
            String::from("must be an object schema")
        } else {
            alloc::format!("must be a {} schema", expected.as_str())
        };
        return Err(DefinitionError::new(context, field, message));
    }

    Ok(schema)
}

pub(super) fn default_name_schema() -> Value {
    let mut map = Object::new();
    map.insert(String::from("maxLength"), Value::unsigned(63));
    map.insert(String::from("minLength"), Value::unsigned(1));
    map.insert(String::from("type"), Value::string("string"));

    Value::object(map)
}

pub(super) fn inject_conditions(raw: &Value, context: &str) -> Result<Value, DefinitionError> {
    if raw.as_object().is_none() {
        return Err(DefinitionError::new(
            context,
            "status_schema",
            "must be an object schema",
        ));
    }
    let mut modified = raw.clone();
    let Some(object) = modified.as_object_mut() else {
        return Err(DefinitionError::new(
            context,
            "status_schema",
            "must be an object schema",
        ));
    };
    if let Some(raw_properties) = object.get_mut("properties") {
        let Some(map) = raw_properties.as_object_mut() else {
            return Err(DefinitionError::new(
                context,
                "status_schema.properties",
                "`properties` must be an object",
            ));
        };
        if map.contains_key("conditions") {
            return Err(DefinitionError::new(
                context,
                "status_schema.properties.conditions",
                "`conditions` is reserved when `conditions = true`",
            ));
        }
        map.insert(String::from("conditions"), conditions::standard_schema());
    } else {
        let mut map = Object::new();
        map.insert(String::from("conditions"), conditions::standard_schema());
        object.insert(String::from("properties"), Value::object(map));
    }

    Ok(modified)
}
