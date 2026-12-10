//! Link JSON wire codec tests.

#[cfg(test)]
mod tests {
    use net_resource::model::{LinkKind, LinkSpec, LinkStatus};
    use net_resource::strings::TEXTS;
    use net_resource::wire::{LINK_SPEC_JSON, LINK_STATUS_JSON};
    use reconcile_api::specs::{JsonError, SpecJson as _, StatusJson as _};
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::text::{FieldPath, Message, Reason};
    use serde_json::{Value, json};

    fn error(field: &'static str, reason: &'static str) -> JsonError {
        JsonError::new(FieldPath::new(field), Reason::new(reason))
    }

    fn condition_json(type_: &str, reason: &str, message: &str) -> Value {
        json!({
            "type": type_,
            "status": "True",
            "reason": reason,
            "message": message,
            "observed_generation": 1_u64,
            "last_transition_time": 10_u64,
        })
    }

    fn text_status(text: &'static str) -> LinkStatus {
        let mut conditions = Set::default();
        let condition = Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::new(text),
            message: Message::new(text),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(10),
        };
        assert!(conditions.set(condition, Timestamp::new(10)));

        LinkStatus {
            conditions,
            ..LinkStatus::default()
        }
    }

    fn status() -> LinkStatus {
        let mut conditions = Set::default();
        let condition = Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::new("DummyPresent"),
            message: Message::new("Dummy link present"),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(10),
        };
        assert!(conditions.set(condition, Timestamp::new(10)));

        LinkStatus {
            ready: true,
            admin: true,
            mtu: Some(1500),
            conditions,
        }
    }

    #[test]
    fn spec_round_trips_through_json() {
        // ARRANGE
        let spec = LinkSpec {
            kind: LinkKind::Dummy,
            up: true,
            mtu: Some(1500),
        };

        // ACT
        let value = LINK_SPEC_JSON.encode(&spec).unwrap();
        let decoded = LINK_SPEC_JSON.decode(&value).unwrap();

        // ASSERT
        assert_eq!(
            value,
            json!({ "kind": "dummy", "up": true, "mtu": 1500_u32 })
        );
        assert_eq!(decoded.downcast_ref::<LinkSpec>(), Some(&spec));
    }

    #[test]
    fn status_round_trips_through_json() {
        // ARRANGE
        let status = status();

        // ACT
        let value = LINK_STATUS_JSON.encode(&status).unwrap();
        let decoded = LINK_STATUS_JSON.decode(&value).unwrap();

        // ASSERT
        assert_eq!(
            value,
            json!({
                "ready": true,
                "admin": true,
                "mtu": 1500_u32,
                "conditions": [{
                    "type": "Ready",
                    "status": "True",
                    "reason": "DummyPresent",
                    "message": "Dummy link present",
                    "observed_generation": 1_u64,
                    "last_transition_time": 10_u64,
                }],
            })
        );
        assert_eq!(decoded.downcast_ref::<LinkStatus>(), Some(&status));
    }

    #[test]
    fn unknown_reason_text_is_rejected() {
        // ARRANGE
        let value = json!({
            "conditions": [{
                "type": "Ready",
                "status": "True",
                "reason": "Bogus",
                "message": "Dummy link present",
                "observed_generation": 1_u64,
                "last_transition_time": 10_u64,
            }],
        });

        // ACT
        let result = LINK_STATUS_JSON.decode(&value);

        // ASSERT
        assert_eq!(
            result.unwrap_err(),
            JsonError::new(FieldPath::new("reason"), Reason::new("UnknownText"))
        );
    }

    #[test]
    fn missing_reason_text_is_reported_as_missing() {
        // ARRANGE
        let mut entry = condition_json("Ready", "DummyPresent", "Dummy link present");
        assert!(entry.as_object_mut().unwrap().remove("reason").is_some());
        let value = json!({ "conditions": [entry] });

        // ACT
        let result = LINK_STATUS_JSON.decode(&value);

        // ASSERT
        assert_eq!(result.unwrap_err(), error("reason", "MissingField"));
    }

    #[test]
    fn non_string_reason_text_is_reported_as_expected_string() {
        // ARRANGE
        let mut entry = condition_json("Ready", "DummyPresent", "Dummy link present");
        entry
            .as_object_mut()
            .unwrap()
            .insert("reason".to_owned(), json!(7_u8));
        let value = json!({ "conditions": [entry] });

        // ACT
        let result = LINK_STATUS_JSON.decode(&value);

        // ASSERT
        assert_eq!(result.unwrap_err(), error("reason", "ExpectedString"));
    }

    #[test]
    fn non_integer_generation_is_reported_as_expected_integer() {
        // ARRANGE
        let mut entry = condition_json("Ready", "DummyPresent", "Dummy link present");
        entry
            .as_object_mut()
            .unwrap()
            .insert("observed_generation".to_owned(), json!(1.5_f64));
        let value = json!({ "conditions": [entry] });

        // ACT
        let result = LINK_STATUS_JSON.decode(&value);

        // ASSERT
        assert_eq!(
            result.unwrap_err(),
            error("observed_generation", "ExpectedInteger")
        );
    }

    #[test]
    fn every_text_entry_round_trips_as_reason_and_message() {
        // ARRANGE
        let statuses: Vec<LinkStatus> = TEXTS.iter().copied().map(text_status).collect();

        // ACT
        let decoded: Vec<Option<LinkStatus>> = statuses
            .iter()
            .map(|status| {
                let value = LINK_STATUS_JSON.encode(status).unwrap();
                LINK_STATUS_JSON
                    .decode(&value)
                    .unwrap()
                    .downcast_ref::<LinkStatus>()
                    .cloned()
            })
            .collect();

        // ASSERT
        for (expected, actual) in statuses.iter().zip(decoded) {
            assert_eq!(actual.as_ref(), Some(expected));
        }
    }

    #[test]
    fn spec_with_an_unknown_field_is_rejected() {
        // ARRANGE
        let value = json!({ "kind": "dummy", "speed": 1000_u32 });

        // ACT
        let result = LINK_SPEC_JSON.decode(&value);

        // ASSERT
        assert_eq!(result.unwrap_err(), error("spec", "InvalidSpec"));
    }

    #[test]
    fn status_that_is_not_an_object_is_rejected() {
        // ARRANGE
        let value = json!([1_u8, 2_u8, 3_u8]);

        // ACT
        let result = LINK_STATUS_JSON.decode(&value);

        // ASSERT
        assert_eq!(result.unwrap_err(), error("status", "ExpectedObject"));
    }

    #[test]
    fn conditions_that_are_not_an_array_are_rejected() {
        // ARRANGE
        let value = json!({ "conditions": {} });

        // ACT
        let result = LINK_STATUS_JSON.decode(&value);

        // ASSERT
        assert_eq!(result.unwrap_err(), error("conditions", "ExpectedArray"));
    }

    #[test]
    fn more_conditions_than_capacity_are_rejected() {
        // ARRANGE
        let entries: Vec<Value> = TEXTS
            .iter()
            .copied()
            .take(Set::CAPACITY + 1)
            .map(|type_| condition_json(type_, "DummyPresent", "Dummy link present"))
            .collect();
        let value = json!({ "conditions": entries });

        // ACT
        let result = LINK_STATUS_JSON.decode(&value);

        // ASSERT
        assert_eq!(
            result.unwrap_err(),
            error("conditions", "TooManyConditions")
        );
    }

    #[test]
    fn encoding_a_foreign_spec_is_rejected() {
        // ARRANGE
        let foreign = LinkStatus::default();

        // ACT
        let result = LINK_SPEC_JSON.encode(&foreign);

        // ASSERT
        assert_eq!(result.unwrap_err(), error("spec", "TypeMismatch"));
    }

    #[test]
    fn encoding_a_foreign_status_is_rejected() {
        // ARRANGE
        let foreign = LinkSpec::default();

        // ACT
        let result = LINK_STATUS_JSON.encode(&foreign);

        // ASSERT
        assert_eq!(result.unwrap_err(), error("status", "TypeMismatch"));
    }

    #[test]
    fn missing_status_fields_default() {
        // ARRANGE
        let value = json!({});

        // ACT
        let decoded = LINK_STATUS_JSON.decode(&value).unwrap();

        // ASSERT
        assert_eq!(
            decoded.downcast_ref::<LinkStatus>(),
            Some(&LinkStatus::default())
        );
    }
}
