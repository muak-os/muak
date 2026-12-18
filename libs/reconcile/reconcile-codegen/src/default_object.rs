//! Object default value expressions for generated code.

use alloc::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::error::{CodegenError, Location};
use crate::{context, default_json, default_value, ident, literal, schema_util};

struct FieldList {
    used: BTreeSet<String>,
    lines: Vec<String>,
}

impl FieldList {
    fn push(
        &mut self,
        kind: &str,
        property: &str,
        value: &str,
        location: &Location<'_>,
    ) -> Result<(), CodegenError> {
        let field = ident::field_name(property);
        if !self.used.insert(field.clone()) {
            return Err(CodegenError::unsupported(
                kind,
                location,
                format!("property `{property}` maps to duplicate field `{field}`"),
            ));
        }
        self.lines.push(format!("{field}: {value}"));

        Ok(())
    }
}

/// Renders an object default expression.
pub(crate) fn expression(
    kind: &str,
    object: &Map<String, Value>,
    value: &Value,
    hint: &str,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    let Some(map) = value.as_object() else {
        return Err(CodegenError::unsupported(
            kind,
            location,
            "default value must be an object",
        ));
    };
    let properties = schema_util::properties_map(kind, object, location)?;
    let required = schema_util::required_names(kind, object, location)?;
    let additional = schema_util::additional_flag(kind, object, location)?;
    let mut fields = FieldList {
        used: BTreeSet::new(),
        lines: Vec::new(),
    };
    for (property_name, property_schema) in schema_util::property_entries(properties) {
        let field_expression = field_value(
            kind,
            (property_name, property_schema),
            map,
            required.contains(property_name.as_str()),
            hint,
            location,
        )?;
        fields.push(kind, property_name, &field_expression, location)?;
    }
    if additional {
        let extra = extra_map_expression(kind, properties, map, location)?;
        fields.push(kind, "extra", &extra, location)?;
    }
    check_unknown(kind, additional, properties, map, location)?;

    Ok(format_object(hint, &fields.lines))
}

fn field_value(
    kind: &str,
    property: (&str, &Value),
    map: &Map<String, Value>,
    required: bool,
    hint: &str,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    let (property_name, property_schema) = property;
    let child_path = context::property(location.path, property_name);
    let child_location = Location {
        section: location.section,
        path: &child_path,
    };
    let child_hint = ident::nested_hint(hint, property_name);
    let property_default = property_schema
        .as_object()
        .and_then(|schema| schema.get("default"));
    if let Some(property_value) = map.get(property_name) {
        let expression = default_value::expression(
            kind,
            property_schema,
            property_value,
            &child_hint,
            &child_location,
        )?;
        if !required && property_default.is_none() {
            return Ok(format!("Some({expression})"));
        }
        return Ok(expression);
    }
    if let Some(default_value) = property_default {
        return default_value::expression(
            kind,
            property_schema,
            default_value,
            &child_hint,
            &child_location,
        );
    }
    if required {
        return Err(CodegenError::unsupported(
            kind,
            &child_location,
            format!("default object is missing required property `{property_name}`"),
        ));
    }

    Ok(String::from("None"))
}

fn extra_map_expression(
    kind: &str,
    properties: Option<&Map<String, Value>>,
    map: &Map<String, Value>,
    location: &Location<'_>,
) -> Result<String, CodegenError> {
    let mut entries = Vec::new();
    for (key, item) in map {
        if properties.is_some_and(|fields_map| fields_map.contains_key(key.as_str())) {
            continue;
        }
        let path = context::join(location.path, key);
        let item_location = Location {
            section: location.section,
            path: &path,
        };
        let item_expression = default_json::expression(kind, item, &item_location)?;
        entries.push(format!(
            "(String::from({}), {item_expression})",
            literal::string(key)
        ));
    }
    if entries.is_empty() {
        Ok(String::from("serde_json::Map::new()"))
    } else {
        Ok(format!(
            "[{}].into_iter().collect::<serde_json::Map<String, serde_json::Value>>()",
            entries.join(", ")
        ))
    }
}

fn check_unknown(
    kind: &str,
    additional: bool,
    properties: Option<&Map<String, Value>>,
    map: &Map<String, Value>,
    location: &Location<'_>,
) -> Result<(), CodegenError> {
    if additional {
        return Ok(());
    }
    let unknown = map
        .keys()
        .find(|key| properties.is_none_or(|fields_map| !fields_map.contains_key(key.as_str())));
    let Some(unknown) = unknown else {
        return Ok(());
    };
    Err(CodegenError::unsupported(
        kind,
        location,
        format!("default object contains unknown property `{unknown}`"),
    ))
}

fn format_object(hint: &str, fields: &[String]) -> String {
    if fields.is_empty() {
        format!("{hint} {{}}")
    } else {
        format!("{hint} {{ {} }}", fields.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::error::Location;

    #[test]
    fn rejects_unknown_property_in_strict_default_object() {
        // ARRANGE
        let schema = json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {"known": {"type": "string"}}
        });
        let object = schema.as_object().unwrap();
        let value = json!({"ghost": true});
        let location = Location {
            section: "spec_schema",
            path: "properties.payload",
        };

        // ACT
        let error =
            super::expression("Bad", object, &value, "BadSpecPayload", &location).unwrap_err();

        // ASSERT
        assert_eq!(error.kind.as_deref(), Some("Bad"));
        assert_eq!(error.path, "properties.payload");
        assert!(
            error
                .message
                .contains("default object contains unknown property `ghost`")
        );
    }
}
