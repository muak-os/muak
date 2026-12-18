//! Borrowed schema validation with allocation-free success paths.

mod containers;
mod path;
mod strings;

use core::cmp::Ordering;

use path::Path;
use serde_json::Value;
use strings::{validate_borrowed, validate_value};

use super::node::{Node, SchemaType};
use super::{Schema, equality, matches};
use crate::failure::ValidationErrors;
use crate::number;

pub(super) fn validate_root(
    schema: &Schema,
    value: &Value,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let root = Path::root();
    validate_node(schema, schema.root, value, &root, root_field, errors);
}

pub(super) fn validate_str(
    schema: &Schema,
    text: &str,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    validate_borrowed(schema, text, root_field, errors);
}

pub(super) fn validate_at_node(
    schema: &Schema,
    node_index: usize,
    value: &Value,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let root = Path::root();
    validate_node(schema, node_index, value, &root, root_field, errors);
}

fn validate_node(
    schema: &Schema,
    node_index: usize,
    value: &Value,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let Some(node) = schema.node(node_index) else {
        return;
    };
    if let Some(kind) = node.kind
        && !matches_kind(value, kind)
    {
        path::push_error(path, root_field, kind.expected_reason(), errors);
        return;
    }
    validate_generic(schema, node, value, path, root_field, errors);

    match node.kind {
        Some(SchemaType::Boolean) | None => {}
        Some(SchemaType::Integer | SchemaType::Number) => {
            validate_number(node, value, path, root_field, errors);
        }
        Some(SchemaType::String) => validate_value(node, value, path, root_field, errors),
        Some(SchemaType::Array) => {
            containers::validate_array(schema, node, value, path, root_field, errors);
        }
        Some(SchemaType::Object) => {
            containers::validate_object(schema, node, value, path, root_field, errors);
        }
    }
}

fn validate_generic(
    schema: &Schema,
    node: &Node,
    value: &Value,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    if let Some(values) = node.enum_values.as_ref()
        && !values
            .iter()
            .any(|candidate| equality::values_match(candidate, value))
    {
        path::push_error(path, root_field, "unsupported value", errors);
    }
    if let Some(expected) = node.const_value.as_ref()
        && !equality::values_match(expected, value)
    {
        path::push_error(path, root_field, "unsupported value", errors);
    }
    if let Some(not_index) = node.not
        && matches::matches_node(schema, not_index, value)
    {
        path::push_error(path, root_field, "not satisfied", errors);
    }
}

fn validate_number(
    node: &Node,
    value: &Value,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let Some(number) = value.as_number() else {
        return;
    };
    if let Some(minimum) = node.minimum.as_ref()
        && number::compare(number, minimum) == Some(Ordering::Less)
    {
        path::push_error(path, root_field, "out of range", errors);
    }
    if let Some(maximum) = node.maximum.as_ref()
        && number::compare(number, maximum) == Some(Ordering::Greater)
    {
        path::push_error(path, root_field, "out of range", errors);
    }
}

fn matches_kind(value: &Value, kind: SchemaType) -> bool {
    match kind {
        SchemaType::Boolean => matches!(value, Value::Bool(_)),
        SchemaType::Integer => matches!(
            value,
            Value::Number(number) if number.is_i64() || number.is_u64()
        ),
        SchemaType::Number => matches!(value, Value::Number(_)),
        SchemaType::String => matches!(value, Value::String(_)),
        SchemaType::Array => matches!(value, Value::Array(_)),
        SchemaType::Object => matches!(value, Value::Object(_)),
    }
}
