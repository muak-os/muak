//! JSON status encoding and decoding for links.

use core::any::Any;

use reconcile_api::codec;
use reconcile_core::definition::ValidationErrors;
use serde_json::{Map, Value};

use super::{conditions, decode_optional_u32, failure};
use crate::LinkStatus;

pub(super) fn decode(value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
    let Some(object) = value.as_object() else {
        return Err(ValidationErrors::from(failure(
            "status",
            "expected an object",
        )));
    };
    let mut errors = ValidationErrors::new();
    codec::reject_unknown_json(
        object,
        &["ready", "admin", "mtu", "conditions"],
        &mut errors,
    );
    let ready = decode_bool(object, "ready", &mut errors);
    let admin = decode_bool(object, "admin", &mut errors);
    let mtu = decode_optional_u32(object, "mtu", &mut errors);
    let conditions = conditions::decode(object, &mut errors);
    errors.finish()?;

    Ok(Box::new(LinkStatus {
        ready,
        admin,
        mtu,
        conditions,
    }))
}

pub(super) fn encode(status: &(dyn Any + Send + Sync)) -> Option<Value> {
    let status = status.downcast_ref::<LinkStatus>()?;
    let mut object = Map::new();
    object.insert("ready".to_owned(), Value::Bool(status.ready));
    object.insert("admin".to_owned(), Value::Bool(status.admin));
    if let Some(mtu) = status.mtu {
        object.insert("mtu".to_owned(), Value::from(mtu));
    }
    let conditions = conditions::encode(&status.conditions);
    object.insert("conditions".to_owned(), Value::Array(conditions));

    Some(Value::Object(object))
}

fn decode_bool(
    object: &Map<String, Value>,
    field: &'static str,
    errors: &mut ValidationErrors,
) -> bool {
    let Some(value) = object.get(field) else {
        return false;
    };
    let Some(flag) = value.as_bool() else {
        errors.push(failure(field, "expected a boolean"));
        return false;
    };

    flag
}

#[cfg(test)]
mod tests {
    use reconcile_core::condition::{Set, State};
    use reconcile_core::definition::ValidationErrors;
    use serde_json::{Value, json};

    use super::{decode, encode};
    use crate::LinkStatus;

    fn rendered(errors: &ValidationErrors) -> Vec<(String, String)> {
        errors
            .iter()
            .map(|error| {
                (
                    error.field.as_str().to_owned(),
                    error.reason.as_str().to_owned(),
                )
            })
            .collect()
    }

    fn decode_err(value: &Value) -> Vec<(String, String)> {
        let errors = decode(value).expect_err("invalid status");

        rendered(&errors)
    }

    #[test]
    fn decodes_defaults() {
        // ARRANGE
        let value = json!({});

        // ACT
        let decoded = decode(&value).unwrap();

        // ASSERT
        assert_eq!(
            decoded.downcast_ref::<LinkStatus>(),
            Some(&LinkStatus::default())
        );
    }

    #[test]
    fn encodes_canonical_object() {
        // ARRANGE
        let status = LinkStatus {
            ready: true,
            admin: true,
            mtu: Some(1500),
            conditions: Set::default(),
        };
        let minimal = LinkStatus::default();

        // ACT
        let full = encode(&status).unwrap();
        let defaulted = encode(&minimal).unwrap();

        // ASSERT
        assert_eq!(
            full,
            json!({"ready": true, "admin": true, "mtu": 1500_u32, "conditions": []})
        );
        assert_eq!(
            defaulted,
            json!({"ready": false, "admin": false, "conditions": []})
        );
    }

    #[test]
    fn encode_returns_none_for_wrong_type() {
        // ARRANGE
        let wrong = 0_u32;

        // ACT
        let encoded = encode(&wrong);

        // ASSERT
        assert!(encoded.is_none());
    }

    #[test]
    fn non_object_is_rejected() {
        // ARRANGE
        let value = json!([]);

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(String::from("status"), String::from("expected an object"))]
        );
    }

    #[test]
    fn wrong_field_types_and_unknown_fields_are_collected() {
        // ARRANGE
        let value = json!({
            "ready": "yes",
            "admin": 1_i32,
            "mtu": "1500",
            "extra": true,
        });

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![
                (String::from("extra"), String::from("unknown field")),
                (String::from("ready"), String::from("expected a boolean")),
                (String::from("admin"), String::from("expected a boolean")),
                (String::from("mtu"), String::from("expected an integer")),
            ]
        );
    }

    #[test]
    fn null_and_negative_mtus_are_rejected() {
        // ARRANGE
        let null = json!({"mtu": null});
        let negative = json!({"mtu": -1_i32});

        // ACT
        let null_errors = decode_err(&null);
        let negative_errors = decode_err(&negative);

        // ASSERT
        assert_eq!(
            null_errors,
            vec![(String::from("mtu"), String::from("expected an integer"))]
        );
        assert_eq!(
            negative_errors,
            vec![(String::from("mtu"), String::from("out of range"))]
        );
    }

    #[test]
    fn non_array_conditions_are_rejected() {
        // ARRANGE
        let value = json!({"conditions": {}});

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(
                String::from("conditions"),
                String::from("expected an array")
            )]
        );
    }

    #[test]
    fn decodes_conditions_with_states_and_owned_text() {
        // ARRANGE
        let value = json!({
            "conditions": [{
                "type": "Degraded",
                "status": "False",
                "reason": "Healthy",
                "message": "all good",
                "observed_generation": 3_u64,
                "last_transition_time": 42_u64,
            }],
        });

        // ACT
        let decoded = decode(&value).unwrap();
        let status = decoded.downcast_ref::<LinkStatus>().unwrap();
        let condition = status.conditions.iter().next().unwrap();

        // ASSERT
        assert_eq!(condition.type_.as_str(), "Degraded");
        assert_eq!(condition.status, State::False);
        assert_eq!(condition.reason.as_str(), "Healthy");
        assert_eq!(condition.message.as_str(), "all good");
        assert_eq!(condition.observed_generation.get(), 3);
        assert_eq!(condition.last_transition_time.get(), 42);
    }

    #[test]
    fn invalid_conditions_are_rejected() {
        // ARRANGE
        let unknown_type = json!({"conditions": [{
            "type": "UnknownType",
            "status": "True",
            "reason": "Ready",
            "message": "ok",
            "observed_generation": 1_u64,
            "last_transition_time": 1_u64,
        }]});
        let unknown_state = json!({"conditions": [{
            "type": "Ready",
            "status": "Yes",
            "reason": "Ready",
            "message": "ok",
            "observed_generation": 1_u64,
            "last_transition_time": 1_u64,
        }]});
        let unknown_field = json!({"conditions": [{
            "type": "Ready",
            "status": "True",
            "reason": "Ready",
            "message": "ok",
            "observed_generation": 1_u64,
            "last_transition_time": 1_u64,
            "extra": true,
        }]});

        // ACT
        let type_errors = decode_err(&unknown_type);
        let state_errors = decode_err(&unknown_state);
        let field_errors = decode_err(&unknown_field);

        // ASSERT
        assert_eq!(
            type_errors,
            vec![(
                String::from("conditions[0].type"),
                String::from("unsupported type")
            )]
        );
        assert_eq!(
            state_errors,
            vec![(
                String::from("conditions[0].status"),
                String::from("unsupported state")
            )]
        );
        assert_eq!(
            field_errors,
            vec![(
                String::from("conditions[0].extra"),
                String::from("unknown field")
            )]
        );
    }

    #[test]
    fn missing_and_mistyped_condition_fields_are_collected() {
        // ARRANGE
        let missing = json!({"conditions": [{}]});
        let mistyped = json!({"conditions": [{
            "type": "Ready",
            "status": 1_i32,
            "reason": 2_i32,
            "message": 3_i32,
            "observed_generation": "4",
            "last_transition_time": -5_i32,
        }]});

        // ACT
        let missing_errors = decode_err(&missing);
        let mistyped_errors = decode_err(&mistyped);

        // ASSERT
        assert_eq!(missing_errors.len(), 6);
        assert_eq!(
            mistyped_errors,
            vec![
                (
                    String::from("conditions[0].status"),
                    String::from("expected a string")
                ),
                (
                    String::from("conditions[0].reason"),
                    String::from("expected a string")
                ),
                (
                    String::from("conditions[0].message"),
                    String::from("expected a string")
                ),
                (
                    String::from("conditions[0].observed_generation"),
                    String::from("expected an integer")
                ),
                (
                    String::from("conditions[0].last_transition_time"),
                    String::from("expected an integer")
                ),
            ]
        );
    }

    #[test]
    fn non_object_condition_is_rejected() {
        // ARRANGE
        let value = json!({"conditions": [1_i32]});

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(
                String::from("conditions[0]"),
                String::from("expected an object")
            )]
        );
    }

    #[test]
    fn duplicate_condition_type_is_rejected() {
        // ARRANGE
        let value = json!({"conditions": [
            {
                "type": "Ready",
                "status": "True",
                "reason": "Ready",
                "message": "ok",
                "observed_generation": 1_u64,
                "last_transition_time": 1_u64,
            },
            {
                "type": "Ready",
                "status": "False",
                "reason": "NotReady",
                "message": "no",
                "observed_generation": 1_u64,
                "last_transition_time": 2_u64,
            },
        ]});

        // ACT
        let errors = decode_err(&value);

        // ASSERT
        assert_eq!(
            errors,
            vec![(
                String::from("conditions[1].type"),
                String::from("duplicate condition type")
            )]
        );
    }
}
