//! Definition document parsing for code generation.

use reconcile_core::definition::Definition;
use serde_json::{Map, Value};

use crate::error::{CodegenError, Location};
use crate::standard;

/// Parsed definition metadata with validated raw schemas.
pub(crate) struct DefinitionDoc {
    /// Parsed definition metadata.
    pub(crate) definition: Definition,
    /// Raw validated spec schema.
    pub(crate) spec_schema: Value,
    /// Raw validated status schema with injected conditions.
    pub(crate) status_schema: Option<Value>,
}

/// Parses definition TOML into code generation inputs.
pub(crate) fn parse(source: &str) -> Result<Vec<DefinitionDoc>, CodegenError> {
    let document = reconcile_toml::convert::parse_value(source).map_err(CodegenError::codec)?;
    let definitions = Definition::parse_document(&document).map_err(CodegenError::definition)?;
    let Some(entries) = document.get("definition").and_then(Value::as_array) else {
        return Err(CodegenError::document(
            "definition document is missing `definition` array",
        ));
    };
    let mut docs = Vec::with_capacity(definitions.len());
    for (index, definition) in definitions.into_iter().enumerate() {
        let Some(entry) = entries.get(index).and_then(Value::as_object) else {
            return Err(CodegenError::document(format!(
                "definition[{index}] is not a table"
            )));
        };
        let spec_schema = schema_field(entry, &definition.kind, "spec_schema")?;
        let status_schema = if definition.status {
            Some(status_schema(entry, &definition)?)
        } else {
            None
        };
        docs.push(DefinitionDoc {
            definition,
            spec_schema,
            status_schema,
        });
    }

    Ok(docs)
}

fn schema_field(
    entry: &Map<String, Value>,
    kind: &str,
    field: &str,
) -> Result<Value, CodegenError> {
    entry.get(field).cloned().ok_or_else(|| {
        let location = Location {
            section: field,
            path: "",
        };
        CodegenError::unsupported(kind, &location, format!("missing `{field}` schema"))
    })
}

fn status_schema(
    entry: &Map<String, Value>,
    definition: &Definition,
) -> Result<Value, CodegenError> {
    let mut schema = schema_field(entry, &definition.kind, "status_schema")?;
    if definition.conditions {
        inject_conditions(&mut schema, &definition.kind)?;
    }

    Ok(schema)
}

fn inject_conditions(schema: &mut Value, kind: &str) -> Result<(), CodegenError> {
    let root = Location {
        section: "status_schema",
        path: "",
    };
    let Some(object) = schema.as_object_mut() else {
        return Err(CodegenError::unsupported(
            kind,
            &root,
            "status schema must be an object",
        ));
    };
    if let Some(properties_value) = object.get_mut("properties") {
        let Some(properties) = properties_value.as_object_mut() else {
            let location = Location {
                section: "status_schema",
                path: "properties",
            };
            return Err(CodegenError::unsupported(
                kind,
                &location,
                "`properties` must be an object",
            ));
        };
        properties.insert(String::from("conditions"), standard::conditions_schema());
    } else {
        let mut properties = Map::new();
        properties.insert(String::from("conditions"), standard::conditions_schema());
        object.insert(String::from("properties"), Value::Object(properties));
    }

    Ok(())
}
