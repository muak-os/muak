//! Allocation-free schema matching used by `not` and default validation helpers.

use core::cmp::Ordering;

use super::Schema;
use super::node::{Node, SchemaType};
use crate::value::{Number, Value, compare_numbers};

pub(super) fn matches_node(schema: &Schema, node_index: usize, value: &Value) -> bool {
    let Some(node) = schema.node(node_index) else {
        return false;
    };
    if let Some(kind) = node.kind
        && !matches_kind(value, kind)
    {
        return false;
    }
    if let Some(values) = node.enum_values.as_ref()
        && !values.iter().any(|candidate| candidate == value)
    {
        return false;
    }
    if let Some(expected) = node.const_value.as_ref()
        && expected != value
    {
        return false;
    }
    if let Some(not_index) = node.not
        && matches_node(schema, not_index, value)
    {
        return false;
    }

    match node.kind {
        Some(SchemaType::Integer | SchemaType::Number) => number_matches(node, value),
        Some(SchemaType::String) => string_matches(node, value),
        Some(SchemaType::Array) => array_matches(schema, node, value),
        Some(SchemaType::Object) => object_matches(schema, node, value),
        Some(SchemaType::Boolean) | None => true,
    }
}

pub(super) fn matches_str(schema: &Schema, node_index: usize, text: &str) -> bool {
    let Some(node) = schema.node(node_index) else {
        return false;
    };
    if let Some(kind) = node.kind
        && kind != SchemaType::String
    {
        return false;
    }
    if let Some(values) = node.enum_values.as_ref()
        && !values
            .iter()
            .any(|candidate| candidate.as_str() == Some(text))
    {
        return false;
    }
    if let Some(expected) = node.const_value.as_ref()
        && expected.as_str() != Some(text)
    {
        return false;
    }
    if let Some(not_index) = node.not
        && matches_str(schema, not_index, text)
    {
        return false;
    }
    if node.kind == Some(SchemaType::String) {
        return string_matches_text(node, text);
    }

    true
}

fn number_matches(node: &Node, value: &Value) -> bool {
    let Some(number) = value.as_number() else {
        return false;
    };
    if !number.is_finite() {
        return false;
    }
    if let Some(minimum) = node.minimum
        && compare_numbers(number, minimum) == Some(Ordering::Less)
    {
        return false;
    }
    if let Some(maximum) = node.maximum
        && compare_numbers(number, maximum) == Some(Ordering::Greater)
    {
        return false;
    }

    true
}

fn string_matches(node: &Node, value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };

    string_matches_text(node, text)
}

fn string_matches_text(node: &Node, text: &str) -> bool {
    let length = text.len();
    if node.min_length.is_some_and(|minimum| length < minimum) {
        return false;
    }
    if node.max_length.is_some_and(|maximum| length > maximum) {
        return false;
    }
    if let Some(forbidden) = node.forbidden_characters.as_ref()
        && text.chars().any(|character| forbidden.contains(character))
    {
        return false;
    }

    !(node.forbid_whitespace && text.chars().any(char::is_whitespace))
}

fn array_matches(schema: &Schema, node: &Node, value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    let length = items.len();
    if node.min_items.is_some_and(|minimum| length < minimum)
        || node.max_items.is_some_and(|maximum| length > maximum)
    {
        return false;
    }

    node.items.is_none_or(|items_index| {
        items
            .iter()
            .all(|item| matches_node(schema, items_index, item))
    })
}

fn object_matches(schema: &Schema, node: &Node, value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    if node
        .required
        .iter()
        .any(|required| !map.contains_key(required))
    {
        return false;
    }
    if !node.additional_properties && map.keys().any(|key| !node.properties.contains_key(key)) {
        return false;
    }

    node.properties.iter().all(|(name, child_index)| {
        map.get(name)
            .is_none_or(|child| matches_node(schema, *child_index, child))
    })
}

const fn matches_kind(value: &Value, kind: SchemaType) -> bool {
    match kind {
        SchemaType::Boolean => matches!(value, Value::Bool(_)),
        SchemaType::Integer => {
            matches!(
                value,
                Value::Number(Number::Signed(_) | Number::Unsigned(_))
            )
        }
        SchemaType::Number => matches!(value, Value::Number(_)),
        SchemaType::String => matches!(value, Value::String(_)),
        SchemaType::Array => matches!(value, Value::Array(_)),
        SchemaType::Object => matches!(value, Value::Object(_)),
    }
}
