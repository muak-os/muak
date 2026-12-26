use api::Code;
use api::error::ApiError;
use serde_json::Value;

const CODE_TABLE: [(Code, &str, u16); 15] = [
    (Code::InvalidRequest, "invalid_request", 400),
    (Code::Unauthenticated, "unauthenticated", 401),
    (Code::PermissionDenied, "permission_denied", 403),
    (Code::NotFound, "not_found", 404),
    (Code::MethodNotAllowed, "method_not_allowed", 405),
    (Code::AlreadyExists, "already_exists", 409),
    (Code::Conflict, "conflict", 409),
    (Code::FailedPrecondition, "failed_precondition", 412),
    (Code::NotInstalled, "not_installed", 412),
    (Code::RequestTooLarge, "request_too_large", 413),
    (Code::UnsupportedMediaType, "unsupported_media_type", 415),
    (Code::Internal, "internal", 500),
    (Code::Unimplemented, "unimplemented", 501),
    (Code::Unavailable, "unavailable", 503),
    (Code::Timeout, "timeout", 504),
];

#[cfg(test)]
mod tests {
    use super::{ApiError, CODE_TABLE, Code, Value};

    #[test]
    fn code_serde_names_match_contract() {
        // ARRANGE
        let expected: Vec<(String, Value)> = CODE_TABLE
            .iter()
            .map(|&(_, name, _)| (format!("\"{name}\""), Value::String(name.to_owned())))
            .collect();

        // ACT
        for ((code, name, _), (raw, value)) in CODE_TABLE.iter().copied().zip(expected) {
            let serialized = serde_json::to_string(&code).expect("serializes code");
            let deserialized: Code =
                serde_json::from_value(value).expect("deserializes known code");
            // ASSERT
            assert_eq!(serialized, raw, "unexpected JSON name for {name}");
            assert_eq!(deserialized, code);
        }
    }

    #[test]
    fn code_serde_rejects_unknown_variant() {
        // ARRANGE
        let value = serde_json::json!("totally_unknown");

        // ACT
        let result = serde_json::from_value::<Code>(value);

        // ASSERT
        assert!(result.is_err(), "unknown error code must be rejected");
    }

    #[test]
    fn code_http_status_matches_exact_table() {
        // ARRANGE
        let expected = CODE_TABLE;

        // ACT
        for (code, name, status) in expected {
            let actual = code.http_status();
            // ASSERT
            assert_eq!(actual, status, "unexpected HTTP status for {name}");
        }
    }

    #[test]
    fn code_from_http_status_maps_known_and_fallback() {
        // ARRANGE
        let known = [
            (400_u16, Code::InvalidRequest),
            (401, Code::Unauthenticated),
            (403, Code::PermissionDenied),
            (404, Code::NotFound),
            (405, Code::MethodNotAllowed),
            (409, Code::Conflict),
            (412, Code::FailedPrecondition),
            (413, Code::RequestTooLarge),
            (415, Code::UnsupportedMediaType),
            (500, Code::Internal),
            (501, Code::Unimplemented),
            (503, Code::Unavailable),
            (504, Code::Timeout),
        ];
        let fallback = [200_u16, 201, 402, 408, 410, 418, 502, 505, 599];

        // ACT
        let mapped: Vec<(u16, Code)> = known
            .iter()
            .copied()
            .map(|(status, _)| (status, Code::from_http_status(status)))
            .collect();
        let fallen_back: Vec<(u16, Code)> = fallback
            .iter()
            .copied()
            .map(|status| (status, Code::from_http_status(status)))
            .collect();

        // ASSERT
        assert_eq!(mapped, known.to_vec());
        for (status, code) in fallen_back {
            assert_eq!(code, Code::Internal, "status {status} should fall back");
        }
    }

    #[test]
    fn error_json_shape_is_exact() {
        // ARRANGE
        let error = ApiError::new(Code::InvalidRequest, "bad config");
        let expected = r#"{"code":"invalid_request","message":"bad config"}"#;

        // ACT
        let serialized = serde_json::to_string(&error).expect("serializes error");
        let parsed: ApiError = serde_json::from_str(expected).expect("deserializes error");

        // ASSERT
        assert_eq!(serialized, expected);
        assert_eq!(parsed, error);
    }

    #[test]
    fn error_constructors_set_code_and_message() {
        // ARRANGE
        let cases = [
            (ApiError::new(Code::Internal, "msg"), Code::Internal),
            (ApiError::invalid_request("msg"), Code::InvalidRequest),
            (ApiError::unauthenticated("msg"), Code::Unauthenticated),
            (ApiError::permission_denied("msg"), Code::PermissionDenied),
            (ApiError::not_found("msg"), Code::NotFound),
            (ApiError::method_not_allowed("msg"), Code::MethodNotAllowed),
            (ApiError::already_exists("msg"), Code::AlreadyExists),
            (ApiError::conflict("msg"), Code::Conflict),
            (
                ApiError::failed_precondition("msg"),
                Code::FailedPrecondition,
            ),
            (ApiError::not_installed("msg"), Code::NotInstalled),
            (ApiError::request_too_large("msg"), Code::RequestTooLarge),
            (
                ApiError::unsupported_media_type("msg"),
                Code::UnsupportedMediaType,
            ),
            (ApiError::unimplemented("msg"), Code::Unimplemented),
            (ApiError::unavailable("msg"), Code::Unavailable),
            (ApiError::timeout("msg"), Code::Timeout),
            (ApiError::internal("msg"), Code::Internal),
        ];

        // ACT
        for (error, expected_code) in cases {
            // ASSERT
            assert_eq!(error.code(), expected_code);
            assert_eq!(error.message(), "msg");
        }
    }

    #[test]
    fn error_display_and_core_error_impl() {
        // ARRANGE
        fn assert_core_error<T: core::error::Error>() {}
        let with_message = ApiError::not_found("missing item");

        // ACT
        assert_core_error::<ApiError>();
        let rendered = with_message.to_string();

        // ASSERT
        assert_eq!(rendered, "missing item");
    }

    #[test]
    fn error_display_empty_message_falls_back_to_code_name() {
        // ARRANGE
        let expected = CODE_TABLE;

        // ACT
        for (code, name, _) in expected {
            let rendered = ApiError::new(code, "").to_string();
            // ASSERT
            assert_eq!(rendered, name, "empty message must render the code name");
        }
    }

    #[test]
    fn crate_root_code_alias_matches_error_module() {
        // ARRANGE
        let code: Code = Code::NotFound;
        let error = ApiError::new(code, "missing");

        // ACT
        let roundtrip = ApiError::new(error.code(), error.message());

        // ASSERT
        assert_eq!(roundtrip, error);
    }
}
