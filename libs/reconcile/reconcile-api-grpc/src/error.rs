//! Maps resource API failures to gRPC statuses with envelope details.

use reconcile_api::error::ApiError;
use serde_json::Value;
use tonic::{Code, Status};

/// Maps one resource API failure to the gRPC status returned by the service.
pub(crate) fn map(error: &ApiError) -> Status {
    let status = error.status_code();
    let envelope = error.to_json();
    let message = match (
        envelope.get("reason").and_then(Value::as_str),
        envelope.get("message").and_then(Value::as_str),
    ) {
        (Some(reason), Some(message)) => {
            let mut text = format!("{reason}: {}", message.trim());
            append_details(&mut text, envelope.get("details"));

            text
        }
        (Some(reason), None) => format!("HTTP {status}: {reason}"),
        (None, Some(message)) => format!("HTTP {status}: {}", message.trim()),
        (None, None) => format!("HTTP {status}"),
    };

    Status::new(grpc_code(status), message)
}

const fn grpc_code(status: u16) -> Code {
    match status {
        400 | 422 => Code::InvalidArgument,
        403 => Code::PermissionDenied,
        404 => Code::NotFound,
        409 => Code::Aborted,
        410 => Code::OutOfRange,
        413 => Code::ResourceExhausted,
        500 => Code::Internal,
        _ => Code::Unknown,
    }
}

fn append_details(text: &mut String, details: Option<&Value>) {
    append_document(text, details);
    append_errors(text, details);
    append_conflict(text, details);
}

fn append_document(text: &mut String, details: Option<&Value>) {
    if let Some(document) = details
        .and_then(|details| details.get("document"))
        .and_then(Value::as_str)
    {
        text.push_str(" (document: ");
        text.push_str(document);
        text.push(')');
    }
}

fn append_errors(text: &mut String, details: Option<&Value>) {
    let Some(errors) = details
        .and_then(|details| details.get("errors"))
        .and_then(Value::as_array)
    else {
        return;
    };
    let rendered = errors
        .iter()
        .filter_map(|error| {
            let field = error.get("field")?.as_str()?;
            let reason = error.get("reason")?.as_str()?;

            Some(format!("{field}: {reason}"))
        })
        .collect::<Vec<_>>()
        .join(", ");

    if !rendered.is_empty() {
        text.push_str(" [");
        text.push_str(&rendered);
        text.push(']');
    }
}

fn append_conflict(text: &mut String, details: Option<&Value>) {
    let (Some(uid), Some(version)) = (
        details
            .and_then(|details| details.get("uid"))
            .map(Value::to_string),
        details
            .and_then(|details| details.get("resource_version"))
            .map(Value::to_string),
    ) else {
        return;
    };

    text.push_str(" [uid: ");
    text.push_str(&uid);
    text.push_str(", resource_version: ");
    text.push_str(&version);
    text.push(']');
}

#[cfg(test)]
mod tests {
    use reconcile_api::error::ApiError;
    use reconcile_core::failure::{ValidationError, ValidationErrors};
    use reconcile_core::meta::{ResourceVersion, Uid};
    use reconcile_core::text::{FieldPath, Reason};
    use tonic::Code;

    use super::map;

    fn validation() -> ValidationErrors {
        ValidationErrors::from(ValidationError::new(
            FieldPath::new("value"),
            Reason::new("Zero"),
        ))
    }

    #[test]
    fn maps_status_codes_to_grpc_codes() {
        // ARRANGE
        let cases = [
            (
                ApiError::BadRequest {
                    message: String::from("bad input"),
                },
                Code::InvalidArgument,
            ),
            (
                ApiError::Invalid {
                    document: None,
                    errors: validation(),
                },
                Code::InvalidArgument,
            ),
            (ApiError::Forbidden, Code::PermissionDenied),
            (ApiError::NotFound, Code::NotFound),
            (
                ApiError::Conflict {
                    uid: Uid::new(1),
                    resource_version: ResourceVersion::new(2),
                },
                Code::Aborted,
            ),
            (ApiError::Gone, Code::OutOfRange),
            (ApiError::RequestTooLarge, Code::ResourceExhausted),
            (ApiError::Internal, Code::Internal),
        ];

        // ACT
        let codes = cases
            .iter()
            .map(|case| map(&case.0).code())
            .collect::<Vec<_>>();

        // ASSERT
        for (index, code) in codes.iter().enumerate() {
            assert_eq!(*code, cases[index].1);
        }
    }

    #[test]
    fn formats_validation_document_and_fields() {
        // ARRANGE
        let mut errors = ValidationErrors::new();
        errors.push(ValidationError::new(
            FieldPath::new("mtu"),
            Reason::new("OutOfRange"),
        ));
        errors.push(ValidationError::new(
            FieldPath::new("up"),
            Reason::new("Required"),
        ));
        let error = ApiError::Invalid {
            document: Some(String::from("Link link0")),
            errors,
        };

        // ACT
        let status = map(&error);

        // ASSERT
        assert_eq!(status.code(), Code::InvalidArgument);
        assert_eq!(
            status.message(),
            "Invalid: Link link0: mtu: OutOfRange, up: Required (document: Link link0) [mtu: OutOfRange, up: Required]"
        );
    }

    #[test]
    fn formats_conflict_identity_details() {
        // ARRANGE
        let error = ApiError::Conflict {
            uid: Uid::new(9),
            resource_version: ResourceVersion::new(4),
        };

        // ACT
        let status = map(&error);

        // ASSERT
        assert_eq!(status.code(), Code::Aborted);
        assert_eq!(
            status.message(),
            "Conflict: conflict with stored resource 9 at version 4 [uid: 9, resource_version: 4]"
        );
    }

    #[test]
    fn formats_stateless_errors_without_details() {
        // ARRANGE
        let cases = [
            (ApiError::NotFound, "NotFound: resource not found"),
            (
                ApiError::RequestTooLarge,
                "RequestTooLarge: request body too large",
            ),
            (ApiError::Internal, "Internal: internal error"),
            (ApiError::Gone, "Gone: watch history is no longer available"),
        ];

        // ACT
        let messages = cases
            .iter()
            .map(|case| map(&case.0).message().to_owned())
            .collect::<Vec<_>>();

        // ASSERT
        for (index, message) in messages.iter().enumerate() {
            assert_eq!(message, cases[index].1);
        }
    }
}
