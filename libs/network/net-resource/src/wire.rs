//! JSON spec and status adapters for the resource API.

use core::any::{Any, TypeId};

use reconcile_api::specs::{JsonError, SpecJson, StatusJson};
use reconcile_core::condition::{Condition, Set, State, Type};
use reconcile_core::meta::{Generation, Timestamp};
use reconcile_core::text::{FieldPath, Message, Reason};
use serde::Deserialize as _;
use serde_json::Value;

use crate::model::{LinkSpec, LinkStatus};
use crate::strings;

const SPEC: FieldPath = FieldPath::new("spec");
const STATUS: FieldPath = FieldPath::new("status");
const TYPE: FieldPath = FieldPath::new("type");
const REASON: FieldPath = FieldPath::new("reason");
const MESSAGE: FieldPath = FieldPath::new("message");
const CONDITIONS: FieldPath = FieldPath::new("conditions");
const READY: FieldPath = FieldPath::new("ready");
const ADMIN: FieldPath = FieldPath::new("admin");
const MTU: FieldPath = FieldPath::new("mtu");
const OBSERVED_GENERATION: FieldPath = FieldPath::new("observed_generation");
const LAST_TRANSITION_TIME: FieldPath = FieldPath::new("last_transition_time");
const TYPE_MISMATCH: Reason = Reason::new("TypeMismatch");
const INVALID_SPEC: Reason = Reason::new("InvalidSpec");
const UNKNOWN_TEXT: Reason = Reason::new("UnknownText");
const MISSING_FIELD: Reason = Reason::new("MissingField");
const EXPECTED_STRING: Reason = Reason::new("ExpectedString");
const UNKNOWN_STATE: Reason = Reason::new("UnknownState");
const EXPECTED_OBJECT: Reason = Reason::new("ExpectedObject");
const EXPECTED_ARRAY: Reason = Reason::new("ExpectedArray");
const EXPECTED_BOOLEAN: Reason = Reason::new("ExpectedBoolean");
const EXPECTED_INTEGER: Reason = Reason::new("ExpectedInteger");
const OUT_OF_RANGE: Reason = Reason::new("OutOfRange");
const TOO_MANY_CONDITIONS: Reason = Reason::new("TooManyConditions");

/// JSON spec codec instance for [`LinkSpec`].
pub static LINK_SPEC_JSON: LinkSpecJson = LinkSpecJson;

/// JSON status codec instance for [`LinkStatus`].
pub static LINK_STATUS_JSON: LinkStatusJson = LinkStatusJson;

/// Spec codecs exposed by the net-resource crate.
pub static SPECS: [&dyn SpecJson; 1] = [&LINK_SPEC_JSON];

/// Status codecs exposed by the net-resource crate.
pub static STATUSES: [&dyn StatusJson; 1] = [&LINK_STATUS_JSON];

/// JSON codec for [`LinkSpec`].
pub struct LinkSpecJson;

/// JSON codec for [`LinkStatus`].
pub struct LinkStatusJson;

impl SpecJson for LinkSpecJson {
    fn decode(&self, value: &Value) -> Result<Box<dyn Any>, JsonError> {
        LinkSpec::deserialize(value)
            .map(|spec| -> Box<dyn Any> { Box::new(spec) })
            .map_err(|_error| JsonError::new(SPEC, INVALID_SPEC))
    }

    fn encode(&self, spec: &dyn Any) -> Result<Value, JsonError> {
        let spec = spec
            .downcast_ref::<LinkSpec>()
            .ok_or_else(|| JsonError::new(SPEC, TYPE_MISMATCH))?;

        serde_json::to_value(spec).map_err(|_error| JsonError::new(SPEC, INVALID_SPEC))
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<LinkSpec>()
    }
}

impl StatusJson for LinkStatusJson {
    fn decode(&self, value: &Value) -> Result<Box<dyn Any>, JsonError> {
        if !value.is_object() {
            return Err(JsonError::new(STATUS, EXPECTED_OBJECT));
        }

        Ok(Box::new(LinkStatus {
            ready: optional_bool(value, READY)?,
            admin: optional_bool(value, ADMIN)?,
            mtu: optional_mtu(value)?,
            conditions: decode_conditions(value)?,
        }))
    }

    fn encode(&self, status: &dyn Any) -> Result<Value, JsonError> {
        let status = status
            .downcast_ref::<LinkStatus>()
            .ok_or_else(|| JsonError::new(STATUS, TYPE_MISMATCH))?;
        let conditions: Vec<Value> = status.conditions.iter().map(condition_value).collect();

        Ok(serde_json::json!({
            "ready": status.ready,
            "admin": status.admin,
            "mtu": status.mtu,
            "conditions": conditions,
        }))
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<LinkStatus>()
    }
}

fn condition_value(condition: &Condition) -> Value {
    serde_json::json!({
        "type": condition.type_.as_str(),
        "status": state_text(condition.status),
        "reason": condition.reason.as_str(),
        "message": condition.message.as_str(),
        "observed_generation": condition.observed_generation.get(),
        "last_transition_time": condition.last_transition_time.get(),
    })
}

const fn state_text(state: State) -> &'static str {
    match state {
        State::True => "True",
        State::False => "False",
        State::Unknown => "Unknown",
    }
}

fn decode_conditions(value: &Value) -> Result<Set, JsonError> {
    let mut conditions = Set::default();
    let Some(entries) = value.get(CONDITIONS.as_str()) else {
        return Ok(conditions);
    };
    let Some(entries) = entries.as_array() else {
        return Err(JsonError::new(CONDITIONS, EXPECTED_ARRAY));
    };

    for entry in entries {
        let condition = decode_condition(entry)?;
        if !conditions.set(condition, condition.last_transition_time) {
            return Err(JsonError::new(CONDITIONS, TOO_MANY_CONDITIONS));
        }
    }

    Ok(conditions)
}

fn decode_condition(value: &Value) -> Result<Condition, JsonError> {
    if !value.is_object() {
        return Err(JsonError::new(CONDITIONS, EXPECTED_OBJECT));
    }

    Ok(Condition {
        type_: Type::new(resolve_text(value, TYPE)?),
        status: decode_state(value)?,
        reason: Reason::new(resolve_text(value, REASON)?),
        message: Message::new(resolve_text(value, MESSAGE)?),
        observed_generation: Generation::new(optional_u64(value, OBSERVED_GENERATION)?),
        last_transition_time: Timestamp::new(optional_u64(value, LAST_TRANSITION_TIME)?),
    })
}

fn decode_state(value: &Value) -> Result<State, JsonError> {
    match value.get(STATUS.as_str()).and_then(Value::as_str) {
        Some("True") => Ok(State::True),
        Some("False") => Ok(State::False),
        Some("Unknown") => Ok(State::Unknown),
        _ => Err(JsonError::new(STATUS, UNKNOWN_STATE)),
    }
}

fn resolve_text(value: &Value, field: FieldPath) -> Result<&'static str, JsonError> {
    let Some(entry) = value.get(field.as_str()) else {
        return Err(JsonError::new(field, MISSING_FIELD));
    };
    let Some(text) = entry.as_str() else {
        return Err(JsonError::new(field, EXPECTED_STRING));
    };

    strings::resolve(text).ok_or_else(|| JsonError::new(field, UNKNOWN_TEXT))
}

fn optional_bool(value: &Value, field: FieldPath) -> Result<bool, JsonError> {
    let Some(entry) = value.get(field.as_str()) else {
        return Ok(false);
    };
    if entry.is_null() {
        return Ok(false);
    }

    entry
        .as_bool()
        .ok_or_else(|| JsonError::new(field, EXPECTED_BOOLEAN))
}

fn optional_mtu(value: &Value) -> Result<Option<u32>, JsonError> {
    let Some(entry) = value.get(MTU.as_str()) else {
        return Ok(None);
    };
    if entry.is_null() {
        return Ok(None);
    }

    let raw = entry
        .as_u64()
        .ok_or_else(|| JsonError::new(MTU, EXPECTED_INTEGER))?;
    u32::try_from(raw)
        .map(Some)
        .map_err(|_error| JsonError::new(MTU, OUT_OF_RANGE))
}

fn optional_u64(value: &Value, field: FieldPath) -> Result<u64, JsonError> {
    let Some(entry) = value.get(field.as_str()) else {
        return Ok(0);
    };
    if entry.is_null() {
        return Ok(0);
    }

    entry
        .as_u64()
        .ok_or_else(|| JsonError::new(field, EXPECTED_INTEGER))
}
