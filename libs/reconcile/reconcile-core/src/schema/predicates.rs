//! Allocation-free constraint predicates shared by matching and validation.

use core::cmp::Ordering;

use serde_json::{Map, Number, Value};

use super::equality::values_match;
use super::node::{Node, SchemaType};
use crate::number;

pub(super) fn matches_kind(value: &Value, kind: SchemaType) -> bool {
    match kind {
        SchemaType::Boolean => matches!(value, Value::Bool(_)),
        SchemaType::Integer => matches!(
            value,
            Value::Number(number) if number.is_i64() || number.is_u64()
        ),
        SchemaType::Number => matches!(value, Value::Number(_)),
        SchemaType::String => matches!(value, Value::String(_)),
        SchemaType::Array => matches!(value, Value::Array(_)),
        SchemaType::Object => matches!(value, Value::Object(_)),
    }
}

pub(super) fn enum_matches(node: &Node, value: &Value) -> bool {
    node.enum_values.as_ref().is_none_or(|values| {
        values
            .iter()
            .any(|candidate| values_match(candidate, value))
    })
}

pub(super) fn const_matches(node: &Node, value: &Value) -> bool {
    node.const_value
        .as_ref()
        .is_none_or(|expected| values_match(expected, value))
}

pub(super) fn enum_matches_str(node: &Node, text: &str) -> bool {
    node.enum_values.as_ref().is_none_or(|values| {
        values
            .iter()
            .any(|candidate| candidate.as_str() == Some(text))
    })
}

pub(super) fn const_matches_str(node: &Node, text: &str) -> bool {
    node.const_value
        .as_ref()
        .is_none_or(|expected| expected.as_str() == Some(text))
}

pub(super) fn number_below_minimum(node: &Node, number: &Number) -> bool {
    node.minimum
        .as_ref()
        .is_some_and(|minimum| number::compare(number, minimum) == Some(Ordering::Less))
}

pub(super) fn number_above_maximum(node: &Node, number: &Number) -> bool {
    node.maximum
        .as_ref()
        .is_some_and(|maximum| number::compare(number, maximum) == Some(Ordering::Greater))
}

pub(super) fn string_within_bounds(node: &Node, text: &str) -> bool {
    !string_too_short(node, text)
        && !string_too_long(node, text)
        && !contains_forbidden(node, text)
        && !contains_whitespace(node, text)
}

pub(super) fn string_too_short(node: &Node, text: &str) -> bool {
    node.min_length.is_some_and(|minimum| text.len() < minimum)
}

pub(super) fn string_too_long(node: &Node, text: &str) -> bool {
    node.max_length.is_some_and(|maximum| text.len() > maximum)
}

pub(super) fn contains_forbidden(node: &Node, text: &str) -> bool {
    node.forbidden_characters
        .as_ref()
        .is_some_and(|forbidden| text.chars().any(|character| forbidden.contains(character)))
}

pub(super) fn contains_whitespace(node: &Node, text: &str) -> bool {
    node.forbid_whitespace && text.chars().any(char::is_whitespace)
}

pub(super) fn array_length_out_of_range(node: &Node, length: usize) -> bool {
    node.min_items.is_some_and(|minimum| length < minimum)
        || node.max_items.is_some_and(|maximum| length > maximum)
}

pub(super) fn missing_required<'a>(
    node: &'a Node,
    map: &'a Map<String, Value>,
) -> impl Iterator<Item = &'a str> + 'a {
    node.required
        .iter()
        .filter(move |required| !map.contains_key(required.as_str()))
        .map(String::as_str)
}

pub(super) fn allows_property(node: &Node, key: &str) -> bool {
    node.additional_properties || node.has_property(key)
}
