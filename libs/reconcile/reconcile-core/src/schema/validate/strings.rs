//! Borrowed and value string schema validation.

use super::path::{Path, push_error};
use crate::failure::ValidationErrors;
use crate::schema::node::{Node, SchemaType};
use crate::schema::{Schema, matches};
use crate::value::Value;

pub(super) fn validate_value(
    node: &Node,
    value: &Value,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let Some(text) = value.as_str() else {
        return;
    };

    validate_constraints(node, text, path, root_field, errors);
}

pub(super) fn validate_borrowed(
    schema: &Schema,
    text: &str,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let root = Path::root();

    validate_borrowed_node(schema, schema.root, text, &root, root_field, errors);
}

fn validate_borrowed_node(
    schema: &Schema,
    node_index: usize,
    text: &str,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let Some(node) = schema.node(node_index) else {
        return;
    };
    if let Some(kind) = node.kind
        && kind != SchemaType::String
    {
        push_error(path, root_field, kind.expected_reason(), errors);
        return;
    }
    if let Some(values) = node.enum_values.as_ref()
        && !values
            .iter()
            .any(|candidate| candidate.as_str() == Some(text))
    {
        push_error(path, root_field, "unsupported value", errors);
    }
    if let Some(expected) = node.const_value.as_ref()
        && expected.as_str() != Some(text)
    {
        push_error(path, root_field, "unsupported value", errors);
    }
    if let Some(not_index) = node.not
        && matches::matches_str(schema, not_index, text)
    {
        push_error(path, root_field, "not satisfied", errors);
    }
    if node.kind == Some(SchemaType::String) {
        validate_constraints(node, text, path, root_field, errors);
    }
}

fn validate_constraints(
    node: &Node,
    text: &str,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let length = text.len();
    if node.min_length.is_some_and(|minimum| length < minimum) {
        push_error(path, root_field, "too short", errors);
    }
    if node.max_length.is_some_and(|maximum| length > maximum) {
        push_error(path, root_field, "too long", errors);
    }
    if let Some(forbidden) = node.forbidden_characters.as_ref()
        && text.chars().any(|character| forbidden.contains(character))
    {
        push_error(path, root_field, "forbidden character", errors);
    }
    if node.forbid_whitespace && text.chars().any(char::is_whitespace) {
        push_error(path, root_field, "whitespace forbidden", errors);
    }
}
