//! Definition document and entry parser.

use serde_json::{Map, Value};

use super::Definition;
use super::columns::parse_columns;
use super::fields::{
    ENTRY_KEYS, default_name_schema, inject_conditions, optional_bool, parse_cardinality,
    parse_schema, reject_unknown, required_string,
};
use super::identity::{parse_short_names, validate_api_version, validate_identifier};
use crate::failure::DefinitionError;
use crate::schema::{Schema, SchemaType};

const DOCUMENT_KEYS: &[&str] = &["api_version", "definition"];
const DOCUMENT_API_VERSION: &str = "muak.dev/v1";

pub(super) fn parse_document(value: &Value) -> Result<Vec<Definition>, DefinitionError> {
    let Some(object) = value.as_object() else {
        return Err(DefinitionError::new(
            "document",
            "",
            "definition document must be an object",
        ));
    };
    reject_unknown(object, DOCUMENT_KEYS, "document")?;
    let api_version = required_string(object, "document", "api_version")?;
    if api_version != DOCUMENT_API_VERSION {
        return Err(DefinitionError::new(
            "document",
            "api_version",
            format!("expected `{DOCUMENT_API_VERSION}`"),
        ));
    }
    let Some(raw_definitions) = object.get("definition") else {
        return Err(DefinitionError::new(
            "document",
            "definition",
            "missing field",
        ));
    };
    let Some(definitions) = raw_definitions.as_array() else {
        return Err(DefinitionError::new(
            "document",
            "definition",
            "expected an array of tables",
        ));
    };
    let mut parsed = Vec::new();
    for (index, entry) in definitions.iter().enumerate() {
        parsed.push(parse_entry(entry, index)?);
    }

    Ok(parsed)
}

fn parse_entry(value: &Value, index: usize) -> Result<Definition, DefinitionError> {
    let base = format!("definition[{index}]");
    let Some(object) = value.as_object() else {
        return Err(DefinitionError::new(
            base,
            "",
            "definition entry must be an object",
        ));
    };
    reject_unknown(object, ENTRY_KEYS, &base)?;
    let api_version = required_string(object, &base, "api_version")?;
    validate_api_version(api_version, &base, "api_version")?;
    let api_version = String::from(api_version);
    let kind = validate_identifier(required_string(object, &base, "kind")?, &base, "kind")?;
    let context = format!("{base} ({kind})");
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
