//! Resource instance entry conversion.

use reconcile_core::definition::Definition;
use reconcile_core::meta::ResourceDocument;
use reconcile_core::name::Name;
use reconcile_core::text::Reason;
use serde_json::Value;

use crate::failure::{CodecError, ResourceFileError};

pub(super) fn parse_many(
    value: Value,
    key: &str,
    definition: &Definition,
    documents: &mut Vec<ResourceDocument>,
) -> Result<(), ResourceFileError> {
    let Value::Array(items) = value else {
        return Err(
            CodecError::at(key, "expected an array of tables for many-cardinality kind").into(),
        );
    };
    for (index, item) in items.into_iter().enumerate() {
        let path = format!("{key}[{index}]");
        parse_object(item, &path, definition, documents)?;
    }

    Ok(())
}

pub(super) fn parse_single(
    value: Value,
    key: &str,
    definition: &Definition,
    documents: &mut Vec<ResourceDocument>,
) -> Result<(), ResourceFileError> {
    if !value.is_object() {
        return Err(CodecError::at(key, "expected a table for single-cardinality kind").into());
    }

    parse_object(value, key, definition, documents)
}

fn parse_object(
    value: Value,
    path: &str,
    definition: &Definition,
    documents: &mut Vec<ResourceDocument>,
) -> Result<(), ResourceFileError> {
    let Value::Object(mut fields) = value else {
        return Err(CodecError::at(path, "resource entry must be a table").into());
    };
    let name_path = format!("{path}.name");
    let Some(raw_name) = fields.remove("name") else {
        return Err(CodecError::at(&name_path, "missing field").into());
    };
    let Value::String(text) = raw_name else {
        return Err(CodecError::at(&name_path, "expected a string").into());
    };
    let name = match Name::new(&text) {
        Ok(name) => name,
        Err(error) => {
            return Err(ResourceFileError::invalid(
                Some(format!("{} {text}", definition.kind)),
                "name",
                Reason::owned(error.to_string()),
            ));
        }
    };
    if documents
        .iter()
        .any(|existing| existing.kind == definition.kind && existing.name == name)
    {
        return Err(ResourceFileError::invalid(
            Some(format!("{} {name}", definition.kind)),
            "name",
            Reason::new("Duplicate"),
        ));
    }
    documents.push(ResourceDocument {
        api_version: definition.api_version.clone(),
        kind: definition.kind.clone(),
        name,
        spec: Value::Object(fields),
    });

    Ok(())
}
