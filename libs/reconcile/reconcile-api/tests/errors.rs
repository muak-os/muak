//! `ApiError` mapping and wire error tests.

#[cfg(test)]
mod tests {
    use reconcile_api::errors::ApiError;
    use reconcile_api::wire::ApiErrorJson;
    use reconcile_core::text::{FieldPath, Reason};
    use reconcile_store::errors::StoreError;

    #[test]
    fn store_errors_map_to_api_errors() {
        // ARRANGE
        let invalid = StoreError::Invalid {
            field: FieldPath::new("value"),
            reason: Reason::new("Zero"),
        };

        // ACT
        let conflict = ApiError::from(StoreError::Conflict);
        let not_found = ApiError::from(StoreError::NotFound);
        let mapped_invalid = ApiError::from(invalid);
        let duplicate = ApiError::from(StoreError::Duplicate);
        let type_mismatch = ApiError::from(StoreError::TypeMismatch);

        // ASSERT
        assert_eq!(conflict, ApiError::Conflict);
        assert_eq!(not_found, ApiError::NotFound);
        assert_eq!(mapped_invalid, invalid.into());
        assert_eq!(
            duplicate,
            ApiError::Invalid {
                field: FieldPath::new("name"),
                reason: Reason::new("Duplicate"),
            }
        );
        assert_eq!(type_mismatch, ApiError::Internal);
    }

    #[test]
    fn error_codes_are_stable() {
        // ARRANGE
        let invalid = ApiError::Invalid {
            field: FieldPath::new("value"),
            reason: Reason::new("Zero"),
        };

        // ACT
        let codes = [
            ApiError::Conflict.code(),
            ApiError::Forbidden.code(),
            ApiError::Internal.code(),
            invalid.code(),
            ApiError::NotFound.code(),
        ];

        // ASSERT
        assert_eq!(
            codes,
            ["conflict", "forbidden", "internal", "invalid", "not-found"]
        );
    }

    #[test]
    fn invalid_wire_error_carries_field_and_reason() {
        // ARRANGE
        let error = ApiError::Invalid {
            field: FieldPath::new("value"),
            reason: Reason::new("Zero"),
        };

        // ACT
        let json = ApiErrorJson::from(error);

        // ASSERT
        assert_eq!(json.code, "invalid");
        assert_eq!(json.message, "value: Zero");
        assert_eq!(json.field.as_deref(), Some("value"));
        assert_eq!(json.reason.as_deref(), Some("Zero"));
    }

    #[test]
    fn simple_wire_error_omits_field_and_reason() {
        // ARRANGE
        let error = ApiError::NotFound;

        // ACT
        let json = ApiErrorJson::from(error);

        // ASSERT
        assert_eq!(json.code, "not-found");
        assert_eq!(json.message, "resource not found");
        assert_eq!(json.field, None);
        assert_eq!(json.reason, None);
    }

    #[test]
    fn display_describes_every_variant() {
        // ARRANGE
        let invalid = ApiError::Invalid {
            field: FieldPath::new("value"),
            reason: Reason::new("Zero"),
        };

        // ACT
        let messages = [
            ApiError::Conflict.to_string(),
            ApiError::Forbidden.to_string(),
            ApiError::Internal.to_string(),
            invalid.to_string(),
            ApiError::NotFound.to_string(),
        ];

        // ASSERT
        assert_eq!(
            messages,
            [
                "resource version or uid conflict",
                "operation is forbidden",
                "internal service error",
                "value: Zero",
                "resource not found",
            ]
        );
    }
}
