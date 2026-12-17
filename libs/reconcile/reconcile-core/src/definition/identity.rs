//! Definition entry identifier and alias validation.

use alloc::string::String;
use alloc::vec::Vec;

use crate::failure::DefinitionError;
use crate::value::Object;

pub(super) fn validate_api_version(
    value: &str,
    context: &str,
    field: &str,
) -> Result<(), DefinitionError> {
    let mut parts = value.split('/');
    let group = parts.next().unwrap_or_default();
    let version = parts.next().unwrap_or_default();
    let extra = parts.next().is_some();
    let valid = !extra && valid_part(group) && valid_part(version);

    if valid {
        Ok(())
    } else {
        Err(DefinitionError::new(
            context,
            field,
            "api_version must contain one `/` with non-empty non-whitespace parts",
        ))
    }
}

pub(super) fn validate_identifier(
    value: &str,
    context: &str,
    field: &str,
) -> Result<String, DefinitionError> {
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        return Err(DefinitionError::new(
            context,
            field,
            "must be a non-empty string without whitespace",
        ));
    }

    Ok(String::from(value))
}

pub(super) fn parse_short_names(
    object: &Object,
    context: &str,
    plural: &str,
    singular: &str,
) -> Result<Vec<String>, DefinitionError> {
    if plural == singular {
        return Err(DefinitionError::new(
            context,
            "singular",
            alloc::format!("duplicate alias `{singular}`"),
        ));
    }
    let Some(raw) = object.get("short_names") else {
        return Ok(Vec::new());
    };
    let Some(items) = raw.as_array() else {
        return Err(DefinitionError::new(
            context,
            "short_names",
            "expected an array of strings",
        ));
    };
    let mut names = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let field = alloc::format!("short_names[{index}]");
        let Some(name) = item.as_str() else {
            return Err(DefinitionError::new(context, field, "expected a string"));
        };
        let name = validate_identifier(name, context, &field)?;
        if name == plural || name == singular || names.contains(&name) {
            return Err(DefinitionError::new(
                context,
                field,
                alloc::format!("duplicate alias `{name}`"),
            ));
        }
        names.push(name);
    }

    Ok(names)
}

fn valid_part(part: &str) -> bool {
    !part.is_empty() && !part.chars().any(char::is_whitespace)
}
