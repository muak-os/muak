//! Standard status condition schema helpers.

use serde_json::{Map, Value};

const CONDITION_FIELDS: &[&str] = &[
    "type",
    "status",
    "reason",
    "message",
    "observed_generation",
    "last_transition_time",
];

/// Builds the injected standard conditions array schema.
pub(crate) fn conditions_schema() -> Value {
    serde_json::json!({
        "type": "array",
        "items": {
            "type": "object",
            "additionalProperties": false,
            "required": [
                "type",
                "status",
                "reason",
                "message",
                "observed_generation",
                "last_transition_time"
            ],
            "properties": {
                "type": {"type": "string", "minLength": 1},
                "status": {"type": "string", "enum": ["True", "False", "Unknown"]},
                "reason": {"type": "string"},
                "message": {"type": "string"},
                "observed_generation": {"type": "integer", "minimum": 0},
                "last_transition_time": {"type": "integer", "minimum": 0}
            }
        }
    })
}

/// Returns whether a schema is the standard conditions array.
pub(crate) fn is_condition_array(schema: &Value) -> bool {
    let Some(object) = schema.as_object() else {
        return false;
    };
    let Some(items) = object.get("items") else {
        return false;
    };

    object.get("type").and_then(Value::as_str) == Some("array") && is_condition_item(items)
}

fn is_condition_item(item: &Value) -> bool {
    let Some(object) = item.as_object() else {
        return false;
    };
    if object
        .get("additionalProperties")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return false;
    }
    let Some(properties) = object.get("properties").and_then(Value::as_object) else {
        return false;
    };
    if properties.len() != CONDITION_FIELDS.len()
        || !CONDITION_FIELDS
            .iter()
            .all(|name| properties.contains_key(*name))
    {
        return false;
    }
    let Some(required) = object.get("required").and_then(Value::as_array) else {
        return false;
    };
    if required.len() != CONDITION_FIELDS.len()
        || !CONDITION_FIELDS
            .iter()
            .all(|name| required.iter().any(|value| value.as_str() == Some(*name)))
    {
        return false;
    }

    object.get("type").and_then(Value::as_str) == Some("object")
        && property_is(properties, "type", "string")
        && property_is(properties, "reason", "string")
        && property_is(properties, "message", "string")
        && property_is(properties, "observed_generation", "integer")
        && property_is(properties, "last_transition_time", "integer")
        && status_schema_matches(properties)
}

fn property_is(properties: &Map<String, Value>, name: &str, expected: &str) -> bool {
    properties
        .get(name)
        .and_then(Value::as_object)
        .and_then(|schema| schema.get("type"))
        .and_then(Value::as_str)
        == Some(expected)
}

fn status_schema_matches(properties: &Map<String, Value>) -> bool {
    let Some(status) = properties.get("status").and_then(Value::as_object) else {
        return false;
    };
    if status.get("type").and_then(Value::as_str) != Some("string") {
        return false;
    }
    let Some(values) = status.get("enum").and_then(Value::as_array) else {
        return false;
    };
    values.len() == 3
        && values.iter().all(Value::is_string)
        && ["True", "False", "Unknown"]
            .iter()
            .all(|expected| values.iter().any(|value| value.as_str() == Some(*expected)))
}

#[cfg(test)]
mod tests {
    use reconcile_core::{definition, failure, schema};

    #[test]
    fn detects_standard_conditions_array() {
        // ARRANGE
        let schema = super::conditions_schema();

        // ACT
        let detected = super::is_condition_array(&schema);
        let mutated = serde_json::json!({"type": "array", "items": {"type": "string"}});
        let other = super::is_condition_array(&mutated);

        // ASSERT
        assert!(detected);
        assert!(!other);
    }

    #[test]
    fn matches_core_injected_conditions_validation() {
        use serde_json::json;

        // ARRANGE
        let document = json!({
            "api_version": "muak.dev/v1",
            "definition": [{
                "api_version": "example.muak.dev/v1",
                "kind": "Thing",
                "plural": "things",
                "singular": "thing",
                "status": true,
                "conditions": true,
                "spec_schema": {"type": "object"},
                "status_schema": {"type": "object", "additionalProperties": false}
            }]
        });
        let definitions = definition::Definition::parse_document(&document).unwrap();
        let core_definition = &definitions[0];
        let schema = schema::Schema::parse(&super::conditions_schema()).unwrap();
        let values = [
            json!([]),
            json!([{
                "type": "Ready",
                "status": "True",
                "reason": "Up",
                "message": "ready",
                "observed_generation": 1_i64,
                "last_transition_time": 2_i64,
            }]),
            json!([{"type": "Ready"}]),
            json!([{
                "type": "",
                "status": "True",
                "reason": "Up",
                "message": "ready",
                "observed_generation": 0_i64,
                "last_transition_time": 0_i64,
            }]),
            json!([{
                "type": "Ready",
                "status": "Maybe",
                "reason": "Up",
                "message": "ready",
                "observed_generation": 0_i64,
                "last_transition_time": 0_i64,
            }]),
            json!([{
                "type": "Ready",
                "status": "True",
                "reason": "Up",
                "message": "ready",
                "observed_generation": -1_i64,
                "last_transition_time": 0_i64,
            }]),
            json!([{
                "type": "Ready",
                "status": "True",
                "reason": "Up",
                "message": "ready",
                "observed_generation": 0_i64,
                "last_transition_time": 0_i64,
                "extra": true,
            }]),
        ];

        // ACT
        let mut core_results = Vec::with_capacity(values.len());
        let mut schema_results = Vec::with_capacity(values.len());
        for conditions in &values {
            let status = json!({"conditions": conditions});
            core_results.push(core_definition.validate_status(&status).is_ok());
            let mut errors = failure::ValidationErrors::new();
            schema.validate(conditions, &mut errors);
            schema_results.push(errors.is_empty());
        }

        // ASSERT
        assert!(core_definition.conditions);
        assert_eq!(
            core_results,
            vec![true, true, false, false, false, false, false]
        );
        assert_eq!(schema_results, core_results);
    }
}
