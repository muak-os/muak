//! Allocation-free schema matching used by `not` and default validation helpers.

use serde_json::Value;

use super::node::{Node, SchemaType};
use super::{Schema, predicates};

pub(super) fn matches_node(schema: &Schema, node_index: usize, value: &Value) -> bool {
    let Some(node) = schema.node(node_index) else {
        return false;
    };
    if let Some(kind) = node.kind
        && !predicates::matches_kind(value, kind)
    {
        return false;
    }
    if !predicates::enum_matches(node, value) || !predicates::const_matches(node, value) {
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
    if !predicates::enum_matches_str(node, text) || !predicates::const_matches_str(node, text) {
        return false;
    }
    if let Some(not_index) = node.not
        && matches_str(schema, not_index, text)
    {
        return false;
    }
    if node.kind == Some(SchemaType::String) {
        return predicates::string_within_bounds(node, text);
    }

    true
}

fn number_matches(node: &Node, value: &Value) -> bool {
    let Some(number) = value.as_number() else {
        return false;
    };

    !predicates::number_below_minimum(node, number)
        && !predicates::number_above_maximum(node, number)
}

fn string_matches(node: &Node, value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };

    predicates::string_within_bounds(node, text)
}

fn array_matches(schema: &Schema, node: &Node, value: &Value) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    if predicates::array_length_out_of_range(node, items.len()) {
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
    if predicates::missing_required(node, map).next().is_some() {
        return false;
    }
    if map
        .keys()
        .any(|key| !predicates::allows_property(node, key))
    {
        return false;
    }

    node.properties
        .iter()
        .map(|entry| (&entry.0, &entry.1))
        .all(|(name, child_index)| {
            map.get(name)
                .is_none_or(|child| matches_node(schema, *child_index, child))
        })
}
