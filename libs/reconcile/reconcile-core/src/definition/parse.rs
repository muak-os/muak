//! Flattened definition object parser.

use serde_json::{Map, Value};

use super::Definition;
use super::columns::parse_columns;
use super::fields::{
    DEFINITION_KEYS, default_name_schema, inject_conditions, optional_bool, parse_cardinality,
    parse_schema, reject_unknown, required_string,
};
use super::identity::{parse_short_names, validate_api_version, validate_identifier};
use crate::failure::DefinitionError;
use crate::schema::{Schema, SchemaType};

const CONTEXT: &str = "definition";

pub(super) fn parse(value: &Value) -> Result<Definition, DefinitionError> {
    let Some(object) = value.as_object() else {
        return Err(DefinitionError::new(
            CONTEXT,
            "",
            "definition must be an object",
        ));
    };
    reject_unknown(object, DEFINITION_KEYS, CONTEXT)?;
    let api_version = required_string(object, CONTEXT, "api_version")?;
    validate_api_version(api_version, CONTEXT, "api_version")?;
    let api_version = String::from(api_version);
    let kind = validate_identifier(required_string(object, CONTEXT, "kind")?, CONTEXT, "kind")?;
    let context = format!("{CONTEXT} ({kind})");
    let plural = validate_identifier(
        required_string(object, &context, "plural")?,
        &context,
        "plural",
    )?;
    let singular = validate_identifier(
        required_string(object, &context, "singular")?,
        &context,
        "singular",
    )?;
    let short_names = parse_short_names(object, &context, &plural, &singular)?;
    let status = optional_bool(object, &context, "status", false)?;
    let conditions = optional_bool(object, &context, "conditions", false)?;
    if conditions && !status {
        return Err(DefinitionError::new(
            &context,
            "conditions",
            "requires `status = true`",
        ));
    }
    let cardinality = parse_cardinality(object, &context)?;
    let name_schema = parse_name_schema(object, &context)?;
    let spec_schema = parse_required_schema(object, &context, "spec_schema")?;
    let status_schema = parse_status_schema(object, &context, status, conditions)?;
    let print_columns = parse_columns(object, &context)?;

    Ok(Definition {
        api_version,
        kind,
        plural,
        singular,
        short_names,
        status,
        conditions,
        cardinality,
        name_schema,
        spec_schema,
        status_schema,
        print_columns,
    })
}

fn parse_name_schema(
    object: &Map<String, Value>,
    context: &str,
) -> Result<Schema, DefinitionError> {
    let default = default_name_schema();
    let raw = object.get("name_schema").unwrap_or(&default);

    let mut schema = parse_schema(raw, "name_schema", context, SchemaType::String)?;
    schema.apply_name_bounds();

    Ok(schema)
}

fn parse_required_schema(
    object: &Map<String, Value>,
    context: &str,
    field: &str,
) -> Result<Schema, DefinitionError> {
    let Some(raw) = object.get(field) else {
        return Err(DefinitionError::new(context, field, "missing field"));
    };

    parse_schema(raw, field, context, SchemaType::Object)
}

fn parse_status_schema(
    object: &Map<String, Value>,
    context: &str,
    status: bool,
    conditions: bool,
) -> Result<Option<Schema>, DefinitionError> {
    if !status {
        if object.contains_key("status_schema") {
            return Err(DefinitionError::new(
                context,
                "status_schema",
                "forbidden when `status = false`",
            ));
        }
        return Ok(None);
    }
    let Some(raw) = object.get("status_schema") else {
        return Err(DefinitionError::new(
            context,
            "status_schema",
            "missing field",
        ));
    };
    let schema = parse_schema(raw, "status_schema", context, SchemaType::Object)?;
    if !conditions {
        return Ok(Some(schema));
    }
    let modified = inject_conditions(raw, context)?;
    let schema = parse_schema(&modified, "status_schema", context, SchemaType::Object)?;

    Ok(Some(schema))
}
