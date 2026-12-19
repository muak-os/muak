//! Standard condition schema injection and uniqueness checks.

use serde_json::Value;

/// Builds the injected standard conditions array schema.
pub(crate) fn standard_schema() -> Value {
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

/// Returns whether status conditions repeat a condition type.
pub(crate) fn has_duplicate_type(status: &Value) -> bool {
    let Some(status_object) = status.as_object() else {
        return false;
    };
    let Some(raw_conditions) = status_object.get("conditions") else {
        return false;
    };
    let Some(items) = raw_conditions.as_array() else {
        return false;
    };
    for (index, item) in items.iter().enumerate() {
        let Some(kind) = condition_type(item) else {
            continue;
        };
        if items
            .iter()
            .take(index)
            .any(|other| condition_type(other) == Some(kind))
        {
            return true;
        }
    }

    false
}

fn condition_type(item: &Value) -> Option<&str> {
    item.as_object()?.get("type")?.as_str()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::failure::ValidationErrors;
    use crate::schema::Schema;

    #[test]
    fn standard_schema_parses_as_array_with_sorted_keys() {
        // ARRANGE
        let schema = standard_schema();

        // ACT
        let parsed = Schema::parse(&schema).unwrap();
        let mut errors = ValidationErrors::new();
        parsed.validate(&Value::Array(Vec::new()), &mut errors);
        let root_keys: Vec<&str> = schema
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let item_keys: Vec<&str> = schema
            .get("items")
            .and_then(Value::as_object)
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();

        // ASSERT
        assert!(errors.is_empty());
        assert_eq!(schema.get("type").and_then(Value::as_str), Some("array"));
        assert_eq!(root_keys, vec!["items", "type"]);
        assert_eq!(
            item_keys,
            vec!["additionalProperties", "properties", "required", "type"]
        );
    }

    #[test]
    fn duplicate_condition_types_are_detected_without_allocating() {
        // ARRANGE
        let status = json!({
            "conditions": [
                {"type": "Ready"},
                {"type": "Progressing"},
                {"type": "Ready"}
            ]
        });
        let unique = json!({
            "conditions": [{"type": "Ready"}, {"type": "Progressing"}]
        });

        // ACT
        let duplicate = has_duplicate_type(&status);
        let unique_result = has_duplicate_type(&unique);

        // ASSERT
        assert!(duplicate);
        assert!(!unique_result);
        assert!(!has_duplicate_type(&Value::Null));
    }
}
