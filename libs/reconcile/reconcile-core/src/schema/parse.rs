//! Schema document parser.

use serde_json::{Map, Value};

use super::constraints::{check_keywords, join_path, parse_generic, parse_type};
use super::node::{Node, SchemaType};
use super::typed::{
    parse_array_constraints, parse_number_constraints, parse_object_constraints,
    parse_string_constraints,
};
use super::{Schema, defaults, validate};
use crate::failure::{SchemaError, ValidationErrors};

#[derive(Clone, Copy)]
struct Context {
    allow_default: bool,
    allow_missing_type: bool,
}

impl Context {
    const fn root() -> Self {
        Self {
            allow_default: false,
            allow_missing_type: false,
        }
    }

    const fn property() -> Self {
        Self {
            allow_default: true,
            allow_missing_type: false,
        }
    }

    const fn nested() -> Self {
        Self {
            allow_default: false,
            allow_missing_type: false,
        }
    }

    const fn negated() -> Self {
        Self {
            allow_default: false,
            allow_missing_type: true,
        }
    }
}

pub(super) fn parse(value: &Value) -> Result<Schema, SchemaError> {
    let mut nodes = Vec::new();
    let root = parse_node(value, &mut nodes, "", Context::root())?;
    let schema = Schema { nodes, root };
    validate_defaults(&schema)?;

    Ok(schema)
}

fn parse_node(
    value: &Value,
    nodes: &mut Vec<Node>,
    prefix: &str,
    context: Context,
) -> Result<usize, SchemaError> {
    let Some(object) = value.as_object() else {
        return Err(SchemaError::new(prefix, "schema must be an object"));
    };
    let kind = parse_type(object, prefix, context.allow_missing_type)?;
    check_keywords(object, prefix, kind, context.allow_default)?;
    let mut node = Node {
        kind,
        ..Node::default()
    };
    parse_generic(object, prefix, &mut node)?;
    match kind {
        Some(SchemaType::Object) => parse_object_constraints(object, prefix, &mut node)?,
        Some(SchemaType::Array) => parse_array_constraints(object, prefix, &mut node)?,
        Some(SchemaType::String) => parse_string_constraints(object, prefix, &mut node)?,
        Some(SchemaType::Integer | SchemaType::Number) => {
            parse_number_constraints(object, prefix, &mut node)?;
        }
        Some(SchemaType::Boolean) | None => {}
    }
    parse_children(object, prefix, kind, &mut node, nodes)?;
    let index = nodes.len();
    nodes.push(node);

    Ok(index)
}

fn parse_children(
    object: &Map<String, Value>,
    prefix: &str,
    kind: Option<SchemaType>,
    node: &mut Node,
    nodes: &mut Vec<Node>,
) -> Result<(), SchemaError> {
    parse_properties(object, prefix, node, nodes)?;
    parse_items(object, prefix, kind, node, nodes)?;
    if let Some(raw) = object.get("not") {
        let path = join_path(prefix, "not");
        let index = parse_node(raw, nodes, &path, Context::negated())?;
        node.not = Some(index);
    }

    Ok(())
}

fn parse_items(
    object: &Map<String, Value>,
    prefix: &str,
    kind: Option<SchemaType>,
    node: &mut Node,
    nodes: &mut Vec<Node>,
) -> Result<(), SchemaError> {
    let Some(raw) = object.get("items") else {
        if kind == Some(SchemaType::Array) {
            return Err(SchemaError::new(
                join_path(prefix, "items"),
                "array schema requires `items`",
            ));
        }
        return Ok(());
    };
    let path = join_path(prefix, "items");
    let index = parse_node(raw, nodes, &path, Context::nested())?;
    node.items = Some(index);

    Ok(())
}

fn parse_properties(
    object: &Map<String, Value>,
    prefix: &str,
    node: &mut Node,
    nodes: &mut Vec<Node>,
) -> Result<(), SchemaError> {
    let Some(raw) = object.get("properties") else {
        return Ok(());
    };
    let path = join_path(prefix, "properties");
    let Some(map) = raw.as_object() else {
        return Err(SchemaError::new(path, "`properties` must be an object"));
    };
    for (name, schema_value) in map {
        let child_path = join_path(&path, name);
        let index = parse_node(schema_value, nodes, &child_path, Context::property())?;
        node.insert_property(String::from(name), index);
    }

    Ok(())
}

fn validate_defaults(schema: &Schema) -> Result<(), SchemaError> {
    check_defaults(schema, schema.root, "")
}

fn check_defaults(schema: &Schema, node_index: usize, prefix: &str) -> Result<(), SchemaError> {
    let Some(node) = schema.node(node_index) else {
        return Ok(());
    };
    if let Some(default) = node.default.as_ref() {
        let normalized = defaults::apply_at(schema, node_index, default);
        let mut errors = ValidationErrors::new();
        validate::validate_at_node(schema, node_index, &normalized, "", &mut errors);
        if !errors.is_empty() {
            return Err(SchemaError::new(
                join_path(prefix, "default"),
                format!("invalid default: {errors}"),
            ));
        }
    }
    for (name, child) in node.properties.iter().map(|entry| (&entry.0, &entry.1)) {
        check_defaults(
            schema,
            *child,
            &join_path(&join_path(prefix, "properties"), name),
        )?;
    }
    if let Some(child) = node.items {
        check_defaults(schema, child, &join_path(prefix, "items"))?;
    }
    if let Some(child) = node.not {
        check_defaults(schema, child, &join_path(prefix, "not"))?;
    }

    Ok(())
}
