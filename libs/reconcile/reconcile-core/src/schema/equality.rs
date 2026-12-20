//! Numeric-aware JSON value equality for schema comparisons.

use serde_json::Value;

use crate::number;

pub(super) fn values_match(left: &Value, right: &Value) -> bool {
    match *left {
        Value::Number(ref left) => match *right {
            Value::Number(ref right) => number::equals(left, right),
            Value::Null
            | Value::Bool(_)
            | Value::String(_)
            | Value::Array(_)
            | Value::Object(_) => false,
        },
        Value::Array(ref left) => match *right {
            Value::Array(ref right) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .zip(right)
                        .all(|(left, right)| values_match(left, right))
            }
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Object(_) => false,
        },
        Value::Object(ref left) => match *right {
            Value::Object(ref right) => {
                left.len() == right.len()
                    && left.iter().all(|(key, value)| {
                        right
                            .get(key)
                            .is_some_and(|other| values_match(value, other))
                    })
            }
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_) => false,
        },
        Value::Null | Value::Bool(_) | Value::String(_) => left == right,
    }
}
