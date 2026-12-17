//! JSON codec implementation for the link kind.

mod condition;
mod conditions;
mod spec;
mod status;

use core::any::Any;

use reconcile_core::definition::{ValidationError, ValidationErrors};
use reconcile_core::text::{FieldPath, Reason};
use serde_json::{Map, Value};

pub(crate) fn decode_spec(value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
    spec::decode(value)
}

pub(crate) fn decode_status(value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
    status::decode(value)
}

pub(crate) fn encode_spec(spec: &(dyn Any + Send + Sync)) -> Option<Value> {
    spec::encode(spec)
}

pub(crate) fn encode_status(status: &(dyn Any + Send + Sync)) -> Option<Value> {
    status::encode(status)
}

const fn failure(field: &'static str, reason: &'static str) -> ValidationError {
    ValidationError::new(FieldPath::new(field), Reason::new(reason))
}

fn owned_failure(field: String, reason: &'static str) -> ValidationError {
    ValidationError::new(FieldPath::owned(field), Reason::new(reason))
}

fn decode_optional_u32(
    object: &Map<String, Value>,
    field: &'static str,
    errors: &mut ValidationErrors,
) -> Option<u32> {
    let value = object.get(field)?;
    if value.as_i64().is_some_and(|number| number < 0) {
        errors.push(failure(field, "out of range"));
        return None;
    }
    let Some(number) = value.as_u64() else {
        errors.push(failure(field, "expected an integer"));
        return None;
    };

    match u32::try_from(number) {
        Ok(number) => Some(number),
        Err(_error) => {
            errors.push(failure(field, "out of range"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use core::any::TypeId;

    use reconcile_api::codec::KindJson as _;
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::text::{Message, Reason};
    use serde_json::json;

    use crate::{CODECS, LINK_JSON, LinkSpec, LinkStatus, LinkType};

    fn ready_condition() -> Condition {
        Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::owned("Ready"),
            message: Message::owned("link is ready"),
            observed_generation: Generation::new(2),
            last_transition_time: Timestamp::new(10),
        }
    }

    #[test]
    fn codec_types_match_link_spec_and_status() {
        // ARRANGE
        let codec = &LINK_JSON;

        // ACT
        let spec_type = codec.spec_type();
        let status_type = codec.status_type();

        // ASSERT
        assert_eq!(spec_type, TypeId::of::<LinkSpec>());
        assert_eq!(status_type, TypeId::of::<LinkStatus>());
        assert_eq!(CODECS.len(), 1);
        assert_eq!(CODECS[0].spec_type(), spec_type);
    }

    #[test]
    fn codec_round_trips_spec() {
        // ARRANGE
        let spec = LinkSpec {
            type_: LinkType::Dummy,
            up: true,
            mtu: Some(1500),
        };

        // ACT
        let encoded = LINK_JSON.encode_spec(&spec).unwrap();
        let decoded = LINK_JSON.decode_spec(&encoded).unwrap();

        // ASSERT
        assert_eq!(
            encoded,
            json!({"type": "dummy", "up": true, "mtu": 1500_u32})
        );
        assert_eq!(decoded.downcast_ref::<LinkSpec>(), Some(&spec));
    }

    #[test]
    fn codec_round_trips_status() {
        // ARRANGE
        let mut conditions = Set::default();
        conditions
            .set(ready_condition(), Timestamp::new(10))
            .unwrap();
        let status = LinkStatus {
            ready: true,
            admin: false,
            mtu: Some(1400),
            conditions,
        };

        // ACT
        let encoded = LINK_JSON.encode_status(&status).unwrap();
        let decoded = LINK_JSON.decode_status(&encoded).unwrap();

        // ASSERT
        assert_eq!(
            encoded,
            json!({
                "ready": true,
                "admin": false,
                "mtu": 1400_u32,
                "conditions": [{
                    "type": "Ready",
                    "status": "True",
                    "reason": "Ready",
                    "message": "link is ready",
                    "observed_generation": 2_u64,
                    "last_transition_time": 10_u64,
                }],
            })
        );
        assert_eq!(decoded.downcast_ref::<LinkStatus>(), Some(&status));
    }

    #[test]
    fn codec_round_trips_progressing_and_degraded_conditions() {
        // ARRANGE
        let mut conditions = Set::default();
        conditions
            .set(
                Condition {
                    type_: Type::PROGRESSING,
                    status: State::Unknown,
                    reason: Reason::owned("Pending"),
                    message: Message::owned("waiting for link"),
                    observed_generation: Generation::new(3),
                    last_transition_time: Timestamp::new(20),
                },
                Timestamp::new(20),
            )
            .unwrap();
        conditions
            .set(
                Condition {
                    type_: Type::DEGRADED,
                    status: State::False,
                    reason: Reason::owned("Healthy"),
                    message: Message::owned("no failure"),
                    observed_generation: Generation::new(3),
                    last_transition_time: Timestamp::new(21),
                },
                Timestamp::new(21),
            )
            .unwrap();
        let status = LinkStatus {
            ready: false,
            admin: false,
            mtu: None,
            conditions,
        };

        // ACT
        let encoded = LINK_JSON.encode_status(&status).unwrap();
        let decoded = LINK_JSON.decode_status(&encoded).unwrap();

        // ASSERT
        assert_eq!(
            encoded,
            json!({
                "ready": false,
                "admin": false,
                "conditions": [
                    {
                        "type": "Progressing",
                        "status": "Unknown",
                        "reason": "Pending",
                        "message": "waiting for link",
                        "observed_generation": 3_u64,
                        "last_transition_time": 20_u64,
                    },
                    {
                        "type": "Degraded",
                        "status": "False",
                        "reason": "Healthy",
                        "message": "no failure",
                        "observed_generation": 3_u64,
                        "last_transition_time": 21_u64,
                    },
                ],
            })
        );
        assert_eq!(decoded.downcast_ref::<LinkStatus>(), Some(&status));
    }

    #[test]
    fn encode_returns_none_for_wrong_types() {
        // ARRANGE
        let wrong = 0_u32;

        // ACT
        let spec = LINK_JSON.encode_spec(&wrong);
        let status = LINK_JSON.encode_status(&wrong);

        // ASSERT
        assert!(spec.is_none());
        assert!(status.is_none());
    }
}
