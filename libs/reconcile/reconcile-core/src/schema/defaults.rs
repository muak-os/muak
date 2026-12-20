//! Recursive default materialization.

use serde_json::{Map, Value};

use super::Schema;
use super::node::SchemaType;

pub(super) fn apply(schema: &Schema, value: &Value) -> Value {
    apply_node(schema, schema.root, value)
}

pub(super) fn apply_at(schema: &Schema, node_index: usize, value: &Value) -> Value {
    apply_node(schema, node_index, value)
}

fn apply_node(schema: &Schema, node_index: usize, value: &Value) -> Value {
    let Some(node) = schema.node(node_index) else {
        return value.clone();
    };

    match node.kind {
        Some(SchemaType::Object) => apply_object(schema, node_index, value),
        Some(SchemaType::Array) => {
            let Some(items_index) = node.items else {
                return value.clone();
            };
            let Some(items) = value.as_array() else {
                return value.clone();
            };
            Value::Array(
                items
                    .iter()
                    .map(|item| apply_node(schema, items_index, item))
                    .collect(),
            )
        }
        _ => value.clone(),
    }
}

fn apply_object(schema: &Schema, node_index: usize, value: &Value) -> Value {
    let Some(node) = schema.node(node_index) else {
        return value.clone();
    };
    let Some(map) = value.as_object() else {
        return value.clone();
    };
    let mut output = Map::new();
    for (key, item) in map {
        let next = match node.property(key) {
            Some(child_index) => apply_node(schema, child_index, item),
            None => item.clone(),
        };
        output.insert(key.clone(), next);
    }
    for (key, child_index) in node.properties.iter().map(|entry| (&entry.0, &entry.1)) {
        if !output.contains_key(key)
            && let Some(default) = schema
                .node(*child_index)
                .and_then(|child| child.default.as_ref())
        {
            output.insert(key.clone(), apply_node(schema, *child_index, default));
        }
    }

    Value::Object(output)
}
