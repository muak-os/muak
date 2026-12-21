//! Wire envelope, status code, and store error mapping tests.

pub mod common;

#[cfg(test)]
mod tests {
    use reconcile_api::errors::ApiError;
    use reconcile_core::failure::{ValidationError, ValidationErrors};
    use reconcile_core::meta::{Generation, ResourceKey, ResourceVersion, Uid};
    use reconcile_core::name::Name;
    use reconcile_core::text::{FieldPath, Reason};
    use reconcile_store::failure::{PersistError, StoreError};
    use serde_json::json;

    use crate::common::bad_message;

    fn failure(field: &'static str, reason: &'static str) -> ValidationError {
        ValidationError::new(FieldPath::new(field), Reason::new(reason))
    }

    #[test]
    fn status_codes_and_reasons_match_the_wire_contract() {
        // ARRANGE
        let cases = [
            (
                ApiError::BadRequest {
                    message: String::from("bad input"),
                },
                400_u16,
                "BadRequest",
            ),
            (
                ApiError::Invalid {
                    document: None,
                    errors: ValidationErrors::from(failure("value", "Zero")),
                },
                422_u16,
                "Invalid",
            ),
            (ApiError::NotFound, 404_u16, "NotFound"),
            (
                ApiError::Conflict {
                    uid: Uid::new(7),
                    resource_version: ResourceVersion::new(3),
                },
                409_u16,
                "Conflict",
            ),
            (ApiError::Forbidden, 403_u16, "Forbidden"),
            (ApiError::Gone, 410_u16, "Gone"),
            (ApiError::RequestTooLarge, 413_u16, "RequestTooLarge"),
            (ApiError::Internal, 500_u16, "Internal"),
        ];

        for (error, status, reason) in cases {
            // ACT
            let code = error.status_code();
            let envelope = error.to_json();

            // ASSERT
            assert_eq!(code, status);
            assert_eq!(envelope.get("reason"), Some(&json!(reason)));
            assert_eq!(
                envelope.get("message").and_then(serde_json::Value::as_str),
                Some(error.to_string().as_str())
            );
        }
    }

    #[test]
    fn invalid_details_carry_document_and_errors() {
        // ARRANGE
        let errors = [failure("value", "Zero"), failure("value", "MustBePositive")]
            .into_iter()
            .collect::<ValidationErrors>();
        let error = ApiError::Invalid {
            document: Some(String::from("Pair pair")),
            errors: errors.clone(),
        };
        let plain = ApiError::Invalid {
            document: None,
            errors,
        };

        // ACT
        let envelope = error.to_json();
        let plain_envelope = plain.to_json();

        // ASSERT
        assert_eq!(
            envelope,
            json!({
                "reason": "Invalid",
                "message": "Pair pair: value: Zero, value: MustBePositive",
                "details": {
                    "document": "Pair pair",
                    "errors": [
                        { "field": "value", "reason": "Zero" },
                        { "field": "value", "reason": "MustBePositive" },
                    ],
                },
            })
        );
        assert_eq!(
            plain_envelope,
            json!({
                "reason": "Invalid",
                "message": "value: Zero, value: MustBePositive",
                "details": {
                    "errors": [
                        { "field": "value", "reason": "Zero" },
                        { "field": "value", "reason": "MustBePositive" },
                    ],
                },
            })
        );
    }

    #[test]
    fn conflict_details_carry_uid_and_resource_version() {
        // ARRANGE
        let error = ApiError::Conflict {
            uid: Uid::new(9),
            resource_version: ResourceVersion::new(4),
        };

        // ACT
        let envelope = error.to_json();

        // ASSERT
        assert_eq!(
            envelope,
            json!({
                "reason": "Conflict",
                "message": "conflict with stored resource 9 at version 4",
                "details": { "uid": 9_u64, "resource_version": 4_u64 },
            })
        );
    }

    #[test]
    fn stateless_errors_omit_details_and_always_include_message() {
        // ARRANGE
        let cases = [
            ApiError::BadRequest {
                message: String::from("bad input"),
            },
            ApiError::NotFound,
            ApiError::Forbidden,
            ApiError::Gone,
            ApiError::RequestTooLarge,
            ApiError::Internal,
        ];

        for error in cases {
            // ACT
            let envelope = error.to_json();

            // ASSERT
            assert!(envelope.get("details").is_none());
            let message = envelope["message"].as_str().unwrap();
            assert_ne!(message, "");
        }
        assert_eq!(ApiError::NotFound.to_string(), "resource not found");
    }

    #[test]
    fn store_errors_map_onto_the_api_error_model() {
        // ARRANGE
        let errors = ValidationErrors::from(failure("value", "Zero"));
        let key = ResourceKey::new(
            crate::common::LINK_API,
            crate::common::LINK_KIND,
            Name::new("link0").unwrap(),
        );

        // ACT
        let not_found = ApiError::from(StoreError::NotFound);
        let unknown_kind = ApiError::from(StoreError::UnknownKind {
            api_version: String::from(crate::common::LINK_API),
            kind: String::from("Ghost"),
        });
        let unknown_version = ApiError::from(StoreError::UnknownApiVersion {
            api_version: String::from("reconcile.dev/v9"),
        });
        let conflict = ApiError::from(StoreError::Conflict {
            uid: Uid::new(2),
            resource_version: ResourceVersion::new(3),
        });
        let invalid = ApiError::from(StoreError::Invalid(errors.clone()));
        let duplicate = ApiError::from(StoreError::Duplicate(key));
        let no_status = ApiError::from(StoreError::NoStatusSubresource);
        let stale = ApiError::from(StoreError::StaleObservedGeneration {
            stored: Generation::new(1),
            requested: Generation::new(0),
        });
        let ahead = ApiError::from(StoreError::AheadOfGeneration {
            generation: Generation::new(1),
            requested: Generation::new(2),
        });
        let limit = ApiError::from(StoreError::InvalidLimit(5));
        let gone = ApiError::from(StoreError::Gone);
        let snapshot = ApiError::from(StoreError::InvalidSnapshot {
            context: String::from("resource[0]"),
            message: String::from("bad uid"),
        });
        let persistence = ApiError::from(StoreError::Persistence(PersistError::new("disk full")));

        // ASSERT
        assert_eq!(not_found, ApiError::NotFound);
        assert_eq!(unknown_kind, ApiError::NotFound);
        assert_eq!(unknown_version, ApiError::NotFound);
        assert_eq!(
            conflict,
            ApiError::Conflict {
                uid: Uid::new(2),
                resource_version: ResourceVersion::new(3),
            }
        );
        assert_eq!(
            invalid,
            ApiError::Invalid {
                document: None,
                errors,
            }
        );
        assert_eq!(
            duplicate,
            ApiError::Invalid {
                document: Some(String::from("Link link0")),
                errors: ValidationErrors::from(failure("name", "Duplicate")),
            }
        );
        assert_eq!(
            no_status,
            ApiError::Invalid {
                document: None,
                errors: ValidationErrors::from(failure("status", "no status subresource")),
            }
        );
        assert_eq!(
            stale,
            ApiError::Invalid {
                document: None,
                errors: ValidationErrors::from(failure(
                    "observed_generation",
                    "StaleObservedGeneration",
                )),
            }
        );
        assert_eq!(
            ahead,
            ApiError::Invalid {
                document: None,
                errors: ValidationErrors::from(
                    failure("observed_generation", "AheadOfGeneration",)
                ),
            }
        );
        assert_eq!(bad_message(limit), "invalid list limit 5");
        assert_eq!(gone, ApiError::Gone);
        assert_eq!(snapshot, ApiError::Internal);
        assert_eq!(persistence, ApiError::Internal);
    }

    #[test]
    fn validation_errors_convert_without_a_document() {
        // ARRANGE
        let error = failure("value", "Zero");

        // ACT
        let single = ApiError::from(error.clone());
        let collection = ApiError::from(ValidationErrors::from(error));

        // ASSERT
        assert_eq!(
            single,
            ApiError::Invalid {
                document: None,
                errors: ValidationErrors::from(failure("value", "Zero")),
            }
        );
        assert_eq!(collection, single);
    }
}
