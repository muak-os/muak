//! Object struct rendering for generated types.

use alloc::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::error::{CodegenError, Location};
use crate::{context, field, render, schema_util, types};

/// Renders an object schema as a Rust struct.
pub(crate) fn render_struct(
    ctx: &mut types::TypeGen,
    kind: &str,
    schema: &Value,
    name: &str,
    allow_conditions: bool,
    location: &Location<'_>,
) -> Result<types::TypeOutput, CodegenError> {
    let Some(object) = schema.as_object() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "schema must be an object",
        ));
    };
    let properties = schema_util::properties_map(kind, object, location)?;
    let required = schema_util::required_names(kind, object, location)?;
    let additional = schema_util::additional_flag(kind, object, location)?;
    ctx.claim(kind, name, location)?;
    let mut fields = Vec::new();
    let mut used_fields = BTreeSet::new();
    let mut default_items = Vec::new();
    let mut nested_items = Vec::new();
    let mut nested_defaults = Vec::new();
    for (property_name, property_schema) in schema_util::property_entries(properties) {
        let child_path = context::property(location.path, property_name);
        let child_location = Location {
            section: location.section,
            path: &child_path,
        };
        let input = field::Input {
            kind,
            owner: name,
            allow_conditions,
            required: required.contains(property_name.as_str()),
            property: property_name,
            schema: property_schema,
            location: child_location,
        };
        let output = field::render(ctx, &input)?;
        if !used_fields.insert(output.field_ident.clone()) {
            return Err(CodegenError::unsupported(
                kind,
                location,
                format!(
                    "property `{property_name}` maps to duplicate field `{}`",
                    output.field_ident
                ),
            ));
        }
        fields.extend(output.lines);
        if let Some(item) = output.default_item {
            default_items.push(item);
        }
        nested_items.extend(output.nested_items);
        nested_defaults.extend(output.nested_defaults);
    }
    ensure_required_schemas(kind, &required, properties, location)?;
    append_flatten(kind, additional, &mut used_fields, &mut fields, location)?;

    Ok(assemble_struct(
        name,
        additional,
        fields,
        default_items,
        nested_items,
        nested_defaults,
    ))
}

fn ensure_required_schemas(
    kind: &str,
    required: &BTreeSet<&str>,
    properties: Option<&Map<String, Value>>,
    location: &Location<'_>,
) -> Result<(), CodegenError> {
    for required_name in required {
        if properties.is_some_and(|map| map.contains_key(*required_name)) {
            continue;
        }
        let path = context::property(location.path, required_name);
        let required_location = Location {
            section: location.section,
            path: &path,
        };
        return Err(CodegenError::unsupported(
            kind,
            &required_location,
            format!("required property `{required_name}` has no schema"),
        ));
    }

    Ok(())
}

fn append_flatten(
    kind: &str,
    additional: bool,
    used_fields: &mut BTreeSet<String>,
    fields: &mut Vec<String>,
    location: &Location<'_>,
) -> Result<(), CodegenError> {
    if !additional {
        return Ok(());
    }
    let flatten_ident = String::from("extra");
    if !used_fields.insert(flatten_ident.clone()) {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "property `extra` collides with additionalProperties map field `extra`",
        ));
    }
    fields.push(String::from("    /// Additional schema properties."));
    fields.push(String::from("    #[serde(flatten)]"));
    fields.push(format!(
        "    pub {flatten_ident}: serde_json::Map<String, serde_json::Value>,"
    ));

    Ok(())
}

fn assemble_struct(
    name: &str,
    additional: bool,
    fields: Vec<String>,
    default_items: Vec<String>,
    nested_items: Vec<String>,
    nested_defaults: Vec<String>,
) -> types::TypeOutput {
    let mut lines = Vec::new();
    lines.push(format!("/// Generated wire type `{name}`."));
    lines.push(String::from(render::DERIVE));
    if !additional {
        lines.push(String::from("#[serde(deny_unknown_fields)]"));
    }
    if fields.is_empty() {
        lines.push(format!("pub struct {name} {{}}"));
    } else {
        lines.push(format!("pub struct {name} {{"));
        lines.extend(fields);
        lines.push(String::from("}"));
    }
    let mut items = Vec::with_capacity(nested_items.len().saturating_add(1));
    items.push(lines.join("\n"));
    items.extend(nested_items);
    let mut defaults =
        Vec::with_capacity(default_items.len().saturating_add(nested_defaults.len()));
    defaults.extend(default_items);
    defaults.extend(nested_defaults);

    types::TypeOutput {
        type_name: name.to_owned(),
        items,
        defaults,
    }
}
