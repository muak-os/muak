//! JSON condition encoding and decoding for link statuses.

use reconcile_core::condition::{self, Condition};
use reconcile_core::definition::ValidationErrors;
use reconcile_core::meta::{Generation, Timestamp};
use reconcile_core::text::{Message, Reason};
use serde_json::{Map, Value, json};

use super::owned_failure;

const KNOWN_FIELDS: [&str; 6] = [
    "type",
    "status",
    "reason",
    "message",
    "observed_generation",
    "last_transition_time",
];

pub(super) fn decode(
    value: &Value,
    index: usize,
    errors: &mut ValidationErrors,
) -> Option<Condition> {
    let Some(object) = value.as_object() else {
        errors.push(owned_failure(field_path(index, ""), "expected an object"));
        return None;
    };
    reject_unknown(object, index, errors);
    let type_ = decode_type(object, index, errors);
    let status = decode_state(object, index, errors);
    let reason = decode_string(object, index, "reason", errors);
    let message = decode_string(object, index, "message", errors);
    let observed_generation = decode_u64(object, index, "observed_generation", errors);
    let last_transition_time = decode_u64(object, index, "last_transition_time", errors);
    let (
        Some(type_),
        Some(status),
        Some(reason),
        Some(message),
        Some(observed_generation),
        Some(last_transition_time),
    ) = (
        type_,
        status,
        reason,
        message,
        observed_generation,
        last_transition_time,
    )
    else {
        return None;
    };

    Some(Condition {
        type_,
        status,
        reason: Reason::owned(reason),
        message: Message::owned(message),
        observed_generation: Generation::new(observed_generation),
        last_transition_time: Timestamp::new(last_transition_time),
    })
}

pub(super) fn encode(condition: &Condition) -> Value {
    json!({
        "type": condition.type_.as_str(),
        "status": state_str(condition.status),
        "reason": condition.reason.as_str(),
        "message": condition.message.as_str(),
        "observed_generation": condition.observed_generation.get(),
        "last_transition_time": condition.last_transition_time.get(),
    })
}

fn reject_unknown(object: &Map<String, Value>, index: usize, errors: &mut ValidationErrors) {
    for key in object.keys() {
        if !KNOWN_FIELDS.contains(&key.as_str()) {
            errors.push(owned_failure(field_path(index, key), "unknown field"));
        }
    }
}

fn decode_type(
    object: &Map<String, Value>,
    index: usize,
    errors: &mut ValidationErrors,
) -> Option<condition::Type> {
    let field = field_path(index, "type");
    let value = required(object, index, "type", errors)?;
    let Some(value) = value.as_str() else {
        errors.push(owned_failure(field, "expected a string"));
        return None;
    };
    let Some(type_) = type_from_str(value) else {
        errors.push(owned_failure(field, "unsupported type"));
        return None;
    };

    Some(type_)
}

fn decode_state(
    object: &Map<String, Value>,
    index: usize,
    errors: &mut ValidationErrors,
) -> Option<condition::State> {
    let field = field_path(index, "status");
    let value = required(object, index, "status", errors)?;
    let Some(value) = value.as_str() else {
        errors.push(owned_failure(field, "expected a string"));
        return None;
    };
    let Some(state) = parse_state(value) else {
        errors.push(owned_failure(field, "unsupported state"));
        return None;
    };

    Some(state)
}

fn decode_string(
    object: &Map<String, Value>,
    index: usize,
    name: &'static str,
    errors: &mut ValidationErrors,
) -> Option<String> {
    let field = field_path(index, name);
    let value = required(object, index, name, errors)?;
    let Some(value) = value.as_str() else {
        errors.push(owned_failure(field, "expected a string"));
        return None;
    };

    Some(value.to_owned())
}

fn decode_u64(
    object: &Map<String, Value>,
    index: usize,
    name: &'static str,
    errors: &mut ValidationErrors,
) -> Option<u64> {
    let field = field_path(index, name);
    let value = required(object, index, name, errors)?;
    let Some(value) = value.as_u64() else {
        errors.push(owned_failure(field, "expected an integer"));
        return None;
    };

    Some(value)
}

fn required<'a>(
    object: &'a Map<String, Value>,
    index: usize,
    name: &'static str,
    errors: &mut ValidationErrors,
) -> Option<&'a Value> {
    let Some(value) = object.get(name) else {
        errors.push(owned_failure(field_path(index, name), "missing field"));
        return None;
    };

    Some(value)
}

fn field_path(index: usize, name: &str) -> String {
    if name.is_empty() {
        format!("conditions[{index}]")
    } else {
        format!("conditions[{index}].{name}")
    }
}

fn type_from_str(value: &str) -> Option<condition::Type> {
    const TYPES: [condition::Type; 3] = [
        condition::Type::READY,
        condition::Type::PROGRESSING,
        condition::Type::DEGRADED,
    ];

    TYPES
        .into_iter()
        .find(|candidate| candidate.as_str() == value)
}

const fn state_str(state: condition::State) -> &'static str {
    match state {
        condition::State::True => "True",
        condition::State::False => "False",
        condition::State::Unknown => "Unknown",
    }
}

fn parse_state(value: &str) -> Option<condition::State> {
    match value {
        "True" => Some(condition::State::True),
        "False" => Some(condition::State::False),
        "Unknown" => Some(condition::State::Unknown),
        _ => None,
    }
}
