//! JSON spec and status codec tests.

#[cfg(test)]
mod tests {
    use core::any::{Any, TypeId};

    use reconcile_api::errors::ApiError;
    use reconcile_api::specs::{JsonError, SpecJson, StatusJson};
    use reconcile_core::text::{FieldPath, Reason};
    use serde_json::{Value, json};

    const VALUE: FieldPath = FieldPath::new("value");
    const SPEC: FieldPath = FieldPath::new("spec");
    const STATUS: FieldPath = FieldPath::new("status");
    const READY: FieldPath = FieldPath::new("ready");
    const EXPECTED_INTEGER: Reason = Reason::new("ExpectedInteger");
    const EXPECTED_BOOLEAN: Reason = Reason::new("ExpectedBoolean");
    const TYPE_MISMATCH: Reason = Reason::new("TypeMismatch");

    #[derive(Clone, Debug, Default, PartialEq)]
    struct TestSpec {
        value: u32,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    struct TestStatus {
        ready: bool,
    }

    struct TestSpecJson;

    struct TestStatusJson;

    impl SpecJson for TestSpecJson {
        fn decode(&self, value: &Value) -> Result<Box<dyn Any>, JsonError> {
            let value = value
                .get(VALUE.as_str())
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| JsonError::new(VALUE, EXPECTED_INTEGER))?;

            Ok(Box::new(TestSpec { value }))
        }

        fn encode(&self, spec: &dyn Any) -> Result<Value, JsonError> {
            let spec = spec
                .downcast_ref::<TestSpec>()
                .ok_or_else(|| JsonError::new(SPEC, TYPE_MISMATCH))?;

            Ok(json!({ "value": spec.value }))
        }

        fn type_id(&self) -> TypeId {
            TypeId::of::<TestSpec>()
        }
    }

    impl StatusJson for TestStatusJson {
        fn decode(&self, value: &Value) -> Result<Box<dyn Any>, JsonError> {
            let ready = value
                .get(READY.as_str())
                .and_then(Value::as_bool)
                .ok_or_else(|| JsonError::new(READY, EXPECTED_BOOLEAN))?;

            Ok(Box::new(TestStatus { ready }))
        }

        fn encode(&self, status: &dyn Any) -> Result<Value, JsonError> {
            let status = status
                .downcast_ref::<TestStatus>()
                .ok_or_else(|| JsonError::new(STATUS, TYPE_MISMATCH))?;

            Ok(json!({ "ready": status.ready }))
        }

        fn type_id(&self) -> TypeId {
            TypeId::of::<TestStatus>()
        }
    }

    #[test]
    fn spec_round_trips_through_json() {
        // ARRANGE
        let codec = TestSpecJson;
        let spec = TestSpec { value: 7 };

        // ACT
        let value = codec.encode(&spec).unwrap();
        let decoded = codec.decode(&value).unwrap();

        // ASSERT
        assert_eq!(value, json!({ "value": 7_u32 }));
        assert_eq!(decoded.downcast_ref::<TestSpec>(), Some(&spec));
    }

    #[test]
    fn status_round_trips_through_json() {
        // ARRANGE
        let codec = TestStatusJson;
        let status = TestStatus { ready: true };

        // ACT
        let value = codec.encode(&status).unwrap();
        let decoded = codec.decode(&value).unwrap();

        // ASSERT
        assert_eq!(value, json!({ "ready": true }));
        assert_eq!(decoded.downcast_ref::<TestStatus>(), Some(&status));
    }

    #[test]
    fn spec_encode_rejects_a_foreign_type() {
        // ARRANGE
        let codec = TestSpecJson;
        let status = TestStatus { ready: true };

        // ACT
        let result = codec.encode(&status);

        // ASSERT
        assert_eq!(result.unwrap_err(), JsonError::new(SPEC, TYPE_MISMATCH));
    }

    #[test]
    fn spec_decode_rejects_a_foreign_value() {
        // ARRANGE
        let codec = TestSpecJson;
        let value = json!("not an object");

        // ACT
        let result = codec.decode(&value);

        // ASSERT
        assert_eq!(result.unwrap_err(), JsonError::new(VALUE, EXPECTED_INTEGER));
    }

    #[test]
    fn type_ids_identify_spec_and_status() {
        // ARRANGE
        let spec = TestSpecJson;
        let status = TestStatusJson;

        // ACT
        let spec_type = SpecJson::type_id(&spec);
        let status_type = StatusJson::type_id(&status);

        // ASSERT
        assert_eq!(spec_type, TypeId::of::<TestSpec>());
        assert_eq!(status_type, TypeId::of::<TestStatus>());
    }

    #[test]
    fn json_error_converts_to_an_invalid_api_error() {
        // ARRANGE
        let error = JsonError::new(VALUE, Reason::new("Zero"));

        // ACT
        let api_error = ApiError::from(error);

        // ASSERT
        assert_eq!(
            api_error,
            ApiError::Invalid {
                field: FieldPath::new("value"),
                reason: Reason::new("Zero"),
            }
        );
        assert_eq!(error.to_string(), "value: Zero");
    }
}
