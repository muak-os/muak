//! Schema validation for arrays and objects.

use serde_json::{Map, Value};

use super::path::{Path, Segment, push_error};
use super::validate_node;
use crate::failure::ValidationErrors;
use crate::schema::node::Node;
use crate::schema::{Schema, predicates};

pub(super) fn validate_array(
    schema: &Schema,
    node: &Node,
    value: &Value,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let Some(items) = value.as_array() else {
        return;
    };
    if predicates::array_length_out_of_range(node, items.len()) {
        push_error(path, root_field, "out of range", errors);
    }
    if let Some(items_index) = node.items {
        for (index, item) in items.iter().enumerate() {
            let child = path.child(Segment::Index(index));
            validate_node(schema, items_index, item, &child, root_field, errors);
        }
    }
}

pub(super) fn validate_object(
    schema: &Schema,
    node: &Node,
    value: &Value,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    let Some(map) = value.as_object() else {
        return;
    };
    for required in predicates::missing_required(node, map) {
        let child = path.child(Segment::Key(required));
        push_error(&child, root_field, "missing field", errors);
    }
    if !node.additional_properties {
        validate_unknown(node, map, path, root_field, errors);
    }
    for (name, child_index) in node.properties.iter().map(|entry| (&entry.0, &entry.1)) {
        if let Some(child_value) = map.get(name) {
            let child = path.child(Segment::Key(name));
            validate_node(
                schema,
                *child_index,
                child_value,
                &child,
                root_field,
                errors,
            );
        }
    }
}

fn validate_unknown(
    node: &Node,
    map: &Map<String, Value>,
    path: &Path<'_>,
    root_field: &'static str,
    errors: &mut ValidationErrors,
) {
    for key in map.keys() {
        if !predicates::allows_property(node, key) {
            let child = path.child(Segment::Key(key));
            push_error(&child, root_field, "unknown field", errors);
        }
    }
}
