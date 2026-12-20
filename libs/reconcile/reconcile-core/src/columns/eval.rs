//! Borrowed print path evaluation.

use serde_json::{Number, Value};

use super::{PrintPath, Selector};
use crate::number;

static NULL: Value = Value::Null;

pub(super) fn evaluate<'a>(path: &PrintPath, root: &'a Value) -> &'a Value {
    let Some(current) = path
        .steps
        .iter()
        .try_fold(root, |current, step| select_step(current, step))
    else {
        return &NULL;
    };

    if is_scalar(current) { current } else { &NULL }
}

const fn is_scalar(value: &Value) -> bool {
    matches!(
        value,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)
    )
}

fn select_step<'a>(current: &'a Value, step: &super::Step) -> Option<&'a Value> {
    let value = current.as_object()?.get(&step.key)?;

    step.selectors
        .iter()
        .try_fold(value, |value, selector| select_selector(value, selector))
}

fn select_selector<'a>(current: &'a Value, selector: &Selector) -> Option<&'a Value> {
    let items = current.as_array()?;
    match *selector {
        Selector::Index(index) => items.get(index),
        Selector::Match {
            ref field,
            ref value,
        } => items.iter().find(|item| matches_field(item, field, value)),
    }
}

fn matches_field(item: &Value, field: &str, value: &str) -> bool {
    item.as_object()
        .and_then(|object| object.get(field))
        .is_some_and(|actual| scalar_matches(actual, value))
}

fn scalar_matches(actual: &Value, expected: &str) -> bool {
    match *actual {
        Value::Null => expected == "null",
        Value::Bool(value) => expected == if value { "true" } else { "false" },
        Value::String(ref value) => value == expected,
        Value::Number(ref number) => {
            parse_number(expected).is_some_and(|parsed| number::equals(number, &parsed))
        }
        Value::Array(_) | Value::Object(_) => false,
    }
}

fn parse_number(text: &str) -> Option<Number> {
    if let Ok(value) = text.parse::<i64>() {
        return Some(Number::from(value));
    }
    if let Ok(value) = text.parse::<u64>() {
        return Some(Number::from(value));
    }

    text.parse::<f64>().ok().and_then(Number::from_f64)
}
