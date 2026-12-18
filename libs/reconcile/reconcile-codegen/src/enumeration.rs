//! String enum rendering for generated types.

use alloc::collections::BTreeSet;

use serde_json::Value;

use crate::error::{CodegenError, Location};
use crate::{context, ident, literal, render, types};

/// Renders a string enum schema as a Rust enum.
pub(crate) fn render(
    ctx: &mut types::TypeGen,
    kind: &str,
    schema: &Value,
    hint: &str,
    default: Option<&Value>,
    location: &Location<'_>,
) -> Result<types::TypeOutput, CodegenError> {
    let Some(object) = schema.as_object() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "schema must be an object",
        ));
    };
    let Some(raw_values) = object.get("enum").and_then(Value::as_array) else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "`enum` must be an array",
        ));
    };
    if raw_values.is_empty() {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "`enum` must not be empty",
        ));
    }
    let mut values = Vec::with_capacity(raw_values.len());
    for (index, raw) in raw_values.iter().enumerate() {
        let Some(value) = raw.as_str() else {
            let path = context::enum_value(location.path, index);
            let value_location = Location {
                section: location.section,
                path: &path,
            };
            return Err(CodegenError::unsupported(
                kind,
                &value_location,
                "non-string enum values are not supported by codegen",
            ));
        };
        values.push(value);
    }
    let mut variants = Vec::with_capacity(values.len());
    let mut used_variants = BTreeSet::new();
    for value in values {
        let variant = ident::variant_name(value);
        if !used_variants.insert(variant.clone()) {
            return Err(CodegenError::unsupported(
                kind,
                location,
                format!("enum value `{value}` produces duplicate variant `{variant}`"),
            ));
        }
        variants.push((variant, value));
    }
    let default_index = if let Some(default_value) = default {
        let Some(text) = default_value.as_str() else {
            return Err(CodegenError::unsupported(
                kind,
                location,
                "enum default must be a string",
            ));
        };
        variants
            .iter()
            .position(|entry| entry.1 == text)
            .ok_or_else(|| {
                CodegenError::unsupported(
                    kind,
                    location,
                    format!("enum default `{text}` is not an enum value"),
                )
            })?
    } else {
        0
    };
    ctx.claim(kind, hint, location)?;
    let mut lines = Vec::with_capacity(variants.len());
    lines.push(format!("/// Generated wire enum `{hint}`."));
    lines.push(String::from(render::DERIVE));
    lines.push(format!("pub enum {hint} {{"));
    for (index, entry) in variants.iter().enumerate() {
        let variant = &entry.0;
        let value = entry.1;
        lines.push(format!("    /// Wire value `{}`.", literal::string(value)));
        if variant.as_str() != value {
            lines.push(format!("    #[serde(rename = {})]", literal::string(value)));
        }
        if index == default_index {
            lines.push(String::from("    #[default]"));
        }
        lines.push(format!("    {variant},"));
    }
    lines.push(String::from("}"));

    Ok(types::TypeOutput {
        type_name: hint.to_owned(),
        items: vec![lines.join("\n")],
        defaults: Vec::new(),
    })
}
