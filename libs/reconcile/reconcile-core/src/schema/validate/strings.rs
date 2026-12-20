//! Borrowed and value string schema validation.

use serde_json::Value;

use super::path::{Path, push_error};
use crate::failure::ValidationErrors;
use crate::schema::node::{Node, SchemaType};
use crate::schema::{Schema, matches, predicates};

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
    if !predicates::enum_matches_str(node, text) {
        push_error(path, root_field, "unsupported value", errors);
    }
    if !predicates::const_matches_str(node, text) {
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
    if predicates::string_too_short(node, text) {
        push_error(path, root_field, "too short", errors);
    }
    if predicates::string_too_long(node, text) {
        push_error(path, root_field, "too long", errors);
    }
    if predicates::contains_forbidden(node, text) {
        push_error(path, root_field, "forbidden character", errors);
    }
    if predicates::contains_whitespace(node, text) {
        push_error(path, root_field, "whitespace forbidden", errors);
    }
}
