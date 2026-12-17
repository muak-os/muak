//! Standard condition schema injection and uniqueness checks.

use alloc::string::String;
use alloc::vec;

use crate::value::{Object, Value};

/// Builds the injected standard conditions array schema.
pub(crate) fn standard_schema() -> Value {
    let item = condition_item();
    let mut object = Object::new();
    object.insert(String::from("type"), Value::string("array"));
    object.insert(String::from("items"), item);

    Value::object(object)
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

fn condition_item() -> Value {
    let mut object = Object::new();
    object.insert(String::from("type"), Value::string("object"));
    object.insert(String::from("additionalProperties"), Value::boolean(false));
    object.insert(
        String::from("required"),
        Value::array(vec![
            Value::string("type"),
            Value::string("status"),
            Value::string("reason"),
            Value::string("message"),
            Value::string("observed_generation"),
            Value::string("last_transition_time"),
        ]),
    );
    let mut properties = Object::new();
    properties.insert(
        String::from("type"),
        Value::object({
            let mut map = Object::new();
            map.insert(String::from("minLength"), Value::unsigned(1));
            map.insert(String::from("type"), Value::string("string"));

            map
        }),
    );
    properties.insert(
        String::from("status"),
        Value::object({
            let mut map = Object::new();
            map.insert(
                String::from("enum"),
                Value::array(vec![
                    Value::string("True"),
                    Value::string("False"),
                    Value::string("Unknown"),
                ]),
            );
            map.insert(String::from("type"), Value::string("string"));

            map
        }),
    );
    properties.insert(String::from("reason"), string_schema());
    properties.insert(String::from("message"), string_schema());
    properties.insert(
        String::from("observed_generation"),
        non_negative_integer_schema(),
    );
    properties.insert(
        String::from("last_transition_time"),
        non_negative_integer_schema(),
    );
    object.insert(String::from("properties"), Value::object(properties));

    Value::object(object)
}

fn string_schema() -> Value {
    let mut map = Object::new();
    map.insert(String::from("type"), Value::string("string"));

    Value::object(map)
}

fn non_negative_integer_schema() -> Value {
    let mut map = Object::new();
    map.insert(String::from("type"), Value::string("integer"));
    map.insert(String::from("minimum"), Value::signed(0));

    Value::object(map)
}

fn condition_type(item: &Value) -> Option<&str> {
    item.as_object()?.get("type")?.as_str()
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;
    use crate::failure::ValidationErrors;
    use crate::schema::Schema;

    #[test]
    fn standard_schema_parses_as_array() {
        // ARRANGE
        let schema = standard_schema();

        // ACT
        let parsed = Schema::parse(&schema).unwrap();
        let mut errors = ValidationErrors::new();
        parsed.validate(&Value::array(Vec::new()), &mut errors);

        // ASSERT
        assert!(errors.is_empty());
        assert_eq!(schema.get("type").and_then(Value::as_str), Some("array"));
    }

    #[test]
    fn duplicate_condition_types_are_detected_without_allocating() {
        // ARRANGE
        let mut first = Object::new();
        first.insert(String::from("type"), Value::string("Ready"));
        let mut second = Object::new();
        second.insert(String::from("type"), Value::string("Ready"));
        let mut third = Object::new();
        third.insert(String::from("type"), Value::string("Progressing"));
        let mut status = Object::new();
        status.insert(
            String::from("conditions"),
            Value::array(vec![
                Value::object(first),
                Value::object(third),
                Value::object(second),
            ]),
        );

        // ACT
        let duplicate = has_duplicate_type(&Value::object(status));

        // ASSERT
        assert!(duplicate);
        assert!(!has_duplicate_type(&Value::Null));
    }
}
