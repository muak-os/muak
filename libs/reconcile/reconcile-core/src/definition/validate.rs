//! Definition-backed name, spec and status validation.

use super::Definition;
use crate::conditions;
use crate::failure::ValidationErrors;
use crate::name::MAX_NAME_LEN;
use crate::text::{FieldPath, Reason};
use crate::value::Value;

pub(super) fn validate_name(definition: &Definition, name: &str) -> Result<(), ValidationErrors> {
    let mut errors = ValidationErrors::new();
    definition
        .name_schema
        .validate_str_at(name, "name", &mut errors);
    let has_short = errors
        .iter()
        .any(|error| error.field.as_str() == "name" && error.reason.as_str() == "too short");
    let has_long = errors
        .iter()
        .any(|error| error.field.as_str() == "name" && error.reason.as_str() == "too long");
    if !has_short && name.is_empty() {
        errors.push_error(FieldPath::new("name"), Reason::new("too short"));
    }
    if !has_long && name.len() > MAX_NAME_LEN {
        errors.push_error(FieldPath::new("name"), Reason::new("too long"));
    }

    errors.finish()
}

pub(super) fn validate_spec(
    definition: &Definition,
    spec: &Value,
) -> Result<Value, ValidationErrors> {
    let normalized = definition.spec_schema.apply_defaults(spec);
    let mut errors = ValidationErrors::new();
    definition
        .spec_schema
        .validate_at(&normalized, "spec", &mut errors);

    if errors.is_empty() {
        Ok(normalized)
    } else {
        Err(errors)
    }
}

pub(super) fn validate_status(
    definition: &Definition,
    status: &Value,
) -> Result<Value, ValidationErrors> {
    let Some(schema) = definition.status_schema.as_ref() else {
        let mut errors = ValidationErrors::new();
        errors.push_error(
            FieldPath::new("status"),
            Reason::new("no status subresource"),
        );
        return Err(errors);
    };
    let normalized = schema.apply_defaults(status);
    let mut errors = ValidationErrors::new();
    schema.validate_at(&normalized, "status", &mut errors);
    if definition.conditions && conditions::has_duplicate_type(&normalized) {
        errors.push_error(
            FieldPath::new("conditions"),
            Reason::new("duplicate condition type"),
        );
    }

    if errors.is_empty() {
        Ok(normalized)
    } else {
        Err(errors)
    }
}
