//! Object field rendering for generated structs.

use serde_json::Value;

use crate::error::{CodegenError, Location};
use crate::{default_value, ident, literal, standard, types};

/// One object property to render as a struct field.
pub(crate) struct Input<'a> {
    /// Resource kind for error context.
    pub(crate) kind: &'a str,
    /// Struct name owning this field.
    pub(crate) owner: &'a str,
    /// Whether standard conditions are recognized.
    pub(crate) allow_conditions: bool,
    /// Whether the property is required.
    pub(crate) required: bool,
    /// Schema property name.
    pub(crate) property: &'a str,
    /// Property schema.
    pub(crate) schema: &'a Value,
    /// Schema location for errors.
    pub(crate) location: Location<'a>,
}

/// Rendered field lines and supporting items.
pub(crate) struct Output {
    /// Generated Rust field identifier.
    pub(crate) field_ident: String,
    /// Attribute and field declaration lines.
    pub(crate) lines: Vec<String>,
    /// Default function item when non-trivial.
    pub(crate) default_item: Option<String>,
    /// Nested type items required by this field.
    pub(crate) nested_items: Vec<String>,
    /// Nested default helper functions required by this field.
    pub(crate) nested_defaults: Vec<String>,
}

struct DefaultParts {
    attr: Option<String>,
    item: Option<String>,
}

/// Renders one object property as a generated struct field.
pub(crate) fn render(ctx: &mut types::TypeGen, input: &Input<'_>) -> Result<Output, CodegenError> {
    let property_default = input
        .schema
        .as_object()
        .and_then(|schema| schema.get("default"));
    let conditions = is_conditions(input);
    let hint = hint(ctx, input);
    let options = types::TypeOptions {
        default: property_default,
        allow_conditions: false,
    };
    let output = types::render_type(
        ctx,
        input.kind,
        input.schema,
        &hint,
        options,
        &input.location,
    )?;
    let field_ident = ident::field_name(input.property);
    let field_type = if input.required || property_default.is_some() || conditions {
        output.type_name.clone()
    } else {
        format!("Option<{}>", output.type_name)
    };
    let mut serde_parts = Vec::new();
    if field_ident != input.property {
        serde_parts.push(format!("rename = {}", literal::string(input.property)));
    }
    let mut default_item = None;
    if let Some(default_value) = property_default {
        let parts = default_parts(
            ctx,
            input.kind,
            input,
            default_value,
            &hint,
            &field_ident,
            &output.type_name,
        )?;
        if let Some(attr) = parts.attr {
            serde_parts.push(attr);
        }
        default_item = parts.item;
    }
    if property_default.is_none() && !input.required {
        serde_parts.push(String::from("default"));
        let skip = if conditions {
            "Vec::is_empty"
        } else {
            "Option::is_none"
        };
        serde_parts.push(format!("skip_serializing_if = {}", literal::string(skip)));
    }
    let mut lines = Vec::new();
    lines.push(format!(
        "    /// Schema property `{}`.",
        literal::string(input.property)
    ));
    if !serde_parts.is_empty() {
        lines.push(format!("    #[serde({})]", serde_parts.join(", ")));
    }
    lines.push(format!("    pub {field_ident}: {field_type},"));

    Ok(Output {
        field_ident,
        lines,
        default_item,
        nested_items: output.items,
        nested_defaults: output.defaults,
    })
}

fn default_parts(
    ctx: &mut types::TypeGen,
    kind: &str,
    input: &Input<'_>,
    default_value: &Value,
    hint: &str,
    field_ident: &str,
    type_name: &str,
) -> Result<DefaultParts, CodegenError> {
    if default_value::is_trivial(input.schema, default_value) {
        return Ok(DefaultParts {
            attr: Some(String::from("default")),
            item: None,
        });
    }
    let fn_name = ident::default_fn_name(input.owner, field_ident);
    ctx.claim_default_fn(kind, &fn_name, input.property, &input.location)?;
    let expression =
        default_value::expression(kind, input.schema, default_value, hint, &input.location)?;
    let constness = default_function_constness(input.schema);

    Ok(DefaultParts {
        attr: Some(format!("default = {}", literal::string(&fn_name))),
        item: Some(format!(
            "{constness}fn {fn_name}() -> {type_name} {{\n    {expression}\n}}"
        )),
    })
}

fn default_function_constness(schema: &Value) -> &'static str {
    let Some(object) = schema.as_object() else {
        return "";
    };
    let schema_type = object.get("type").and_then(Value::as_str);
    let is_scalar = matches!(schema_type, Some("boolean" | "integer" | "number"));
    let is_enum = schema_type == Some("string") && object.contains_key("enum");
    if is_scalar || is_enum { "const " } else { "" }
}

fn is_conditions(input: &Input<'_>) -> bool {
    input.allow_conditions
        && input.property == "conditions"
        && standard::is_condition_array(input.schema)
}

fn hint(ctx: &types::TypeGen, input: &Input<'_>) -> String {
    if is_conditions(input) {
        return ctx.condition_type_name();
    }

    ident::nested_hint(input.owner, input.property)
}
