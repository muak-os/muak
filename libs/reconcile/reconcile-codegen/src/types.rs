//! Schema-to-Rust type resolution.

use alloc::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::error::{CodegenError, Location};
use crate::{context, enumeration, object};

/// Generated Rust type name and supporting items.
pub(crate) struct TypeOutput {
    /// Rust type expression for the schema.
    pub(crate) type_name: String,
    /// Generated type items in deterministic order.
    pub(crate) items: Vec<String>,
    /// Generated default helper functions in deterministic order.
    pub(crate) defaults: Vec<String>,
}

/// Options controlling recursive schema type rendering.
#[derive(Clone, Copy, Default)]
pub(crate) struct TypeOptions<'a> {
    /// Property default value used to select enum defaults.
    pub(crate) default: Option<&'a Value>,
    /// Whether standard status conditions are recognized.
    pub(crate) allow_conditions: bool,
}

/// Shared naming state while resolving one definition schema.
pub(crate) struct TypeGen {
    kind_pascal: String,
    used_names: BTreeSet<String>,
    default_fns: BTreeSet<String>,
}

impl TypeGen {
    /// Creates a type generator for one kind type prefix.
    pub(crate) fn new(kind_pascal: &str) -> Self {
        Self {
            kind_pascal: kind_pascal.to_owned(),
            used_names: BTreeSet::new(),
            default_fns: BTreeSet::new(),
        }
    }

    /// Returns the standard condition struct name for this kind.
    pub(crate) fn condition_type_name(&self) -> String {
        format!("{}Condition", self.kind_pascal)
    }

    /// Claims a generated type name.
    pub(crate) fn claim(
        &mut self,
        kind: &str,
        name: &str,
        location: &Location<'_>,
    ) -> Result<(), CodegenError> {
        if self.used_names.insert(name.to_owned()) {
            Ok(())
        } else {
            Err(CodegenError::unsupported(
                kind,
                location,
                format!("generated type name `{name}` collides with another type"),
            ))
        }
    }

    /// Claims a generated default helper function name.
    pub(crate) fn claim_default_fn(
        &mut self,
        kind: &str,
        name: &str,
        property: &str,
        location: &Location<'_>,
    ) -> Result<(), CodegenError> {
        if self.default_fns.insert(name.to_owned()) {
            Ok(())
        } else {
            Err(CodegenError::unsupported(
                kind,
                location,
                format!(
                    "property `{property}` generates default function `{name}` that collides with another default function"
                ),
            ))
        }
    }
}

/// Maps a schema node into a Rust type expression and supporting items.
pub(crate) fn render_type(
    ctx: &mut TypeGen,
    kind: &str,
    schema: &Value,
    hint: &str,
    options: TypeOptions<'_>,
    location: &Location<'_>,
) -> Result<TypeOutput, CodegenError> {
    let Some(object) = schema.as_object() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "schema must be an object",
        ));
    };
    let Some(schema_type) = object.get("type").and_then(Value::as_str) else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "schema requires a string `type`",
        ));
    };
    let has_enum = object.contains_key("enum");
    match schema_type {
        "boolean" => scalar(kind, location, "bool", has_enum),
        "integer" => scalar(kind, location, "i64", has_enum),
        "number" => scalar(kind, location, "f64", has_enum),
        "string" => render_string(ctx, kind, schema, hint, options, location, has_enum),
        "array" => render_array(ctx, kind, object, hint, location, has_enum),
        "object" => {
            if has_enum {
                return Err(enum_not_supported(kind, location));
            }
            object::render_struct(ctx, kind, schema, hint, options.allow_conditions, location)
        }
        other => Err(CodegenError::unsupported(
            kind,
            location,
            format!("unsupported schema type `{other}`"),
        )),
    }
}

fn render_string(
    ctx: &mut TypeGen,
    kind: &str,
    schema: &Value,
    hint: &str,
    options: TypeOptions<'_>,
    location: &Location<'_>,
    has_enum: bool,
) -> Result<TypeOutput, CodegenError> {
    if has_enum {
        return enumeration::render(ctx, kind, schema, hint, options.default, location);
    }

    scalar(kind, location, "String", false)
}

fn render_array(
    ctx: &mut TypeGen,
    kind: &str,
    object: &Map<String, Value>,
    hint: &str,
    location: &Location<'_>,
    has_enum: bool,
) -> Result<TypeOutput, CodegenError> {
    if has_enum {
        return Err(enum_not_supported(kind, location));
    }
    let Some(items) = object.get("items") else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "array schema requires `items`",
        ));
    };
    let item_path = context::items(location.path);
    let item_location = Location {
        section: location.section,
        path: &item_path,
    };
    let item_is_array = items
        .as_object()
        .and_then(|node| node.get("type"))
        .and_then(Value::as_str)
        == Some("array");
    let item_hint = if item_is_array {
        format!("{hint}Item")
    } else {
        hint.to_owned()
    };
    let item = render_type(
        ctx,
        kind,
        items,
        &item_hint,
        TypeOptions::default(),
        &item_location,
    )?;

    Ok(TypeOutput {
        type_name: format!("Vec<{}>", item.type_name),
        items: item.items,
        defaults: item.defaults,
    })
}

fn scalar(
    kind: &str,
    location: &Location<'_>,
    type_name: &str,
    has_enum: bool,
) -> Result<TypeOutput, CodegenError> {
    if has_enum {
        return Err(enum_not_supported(kind, location));
    }

    Ok(TypeOutput {
        type_name: String::from(type_name),
        items: Vec::new(),
        defaults: Vec::new(),
    })
}

fn enum_not_supported(kind: &str, location: &Location<'_>) -> CodegenError {
    CodegenError::unsupported(kind, location, "enum is supported only on string schemas")
}
