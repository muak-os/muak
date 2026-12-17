//! Borrowed print path evaluation.

use core::cmp::Ordering;

use super::{PrintPath, Selector};
use crate::value::{Number, Value, compare_numbers};

static NULL: Value = Value::Null;

pub(super) fn evaluate<'a>(path: &PrintPath, root: &'a Value) -> &'a Value {
    let Some(current) = path
        .steps
        .iter()
        .try_fold(root, |current, step| select_step(current, step))
    else {
        return &NULL;
    };

    if current.is_scalar() { current } else { &NULL }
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
        Value::Number(number) => parse_number(expected)
            .is_some_and(|parsed| compare_numbers(number, parsed) == Some(Ordering::Equal)),
        Value::Array(_) | Value::Object(_) => false,
    }
}

fn parse_number(text: &str) -> Option<Number> {
    if let Ok(value) = text.parse::<i64>() {
        return Some(Number::Signed(value));
    }
    if let Ok(value) = text.parse::<u64>() {
        return Some(Number::Unsigned(value));
    }

    text.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .map(Number::Float)
}
