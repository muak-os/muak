use anyhow::Error as AnyhowError;
use api::error::{ApiError, Code};
use tonic::{Code as TonicCode, Status};
use tui::console::Console;

// Handles and displays errors with user-friendly messages.
pub(super) fn handle_error(error: &AnyhowError, console: &Console) {
    let message = status_message(error);
    drop(console.error(&message));
}

// Resolves the user-facing error message from the error chain.
fn status_message(error: &AnyhowError) -> String {
    if let Some(api_error) = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ApiError>())
    {
        return api_status_message(api_error);
    }
    if let Some(status) = error.downcast_ref::<Status>() {
        return legacy_status_message(status).to_owned();
    }

    format!("{error:#}")
}

// Maps a typed API error to a user-facing message.
fn api_status_message(error: &ApiError) -> String {
    match error.code() {
        Code::NotInstalled => {
            "Server not installed. Run 'muakctl install --config <path>' to set up.".to_owned()
        }
        Code::Unauthenticated => {
            "Authentication required. Run 'muakctl auth' to access this resource on the server."
                .to_owned()
        }
        Code::PermissionDenied => {
            "Permission denied. You don't have access to this resource.".to_owned()
        }
        Code::Unavailable => "Server unavailable. Check if the server is running.".to_owned(),
        Code::Timeout => "Request timed out.".to_owned(),
        Code::InvalidRequest
        | Code::NotFound
        | Code::MethodNotAllowed
        | Code::AlreadyExists
        | Code::Conflict
        | Code::FailedPrecondition
        | Code::RequestTooLarge
        | Code::UnsupportedMediaType
        | Code::Unimplemented
        | Code::Internal => error.message().to_owned(),
    }
}

// Maps a legacy gRPC status to a user-facing message.
fn legacy_status_message(status: &Status) -> &str {
    match status.code() {
        TonicCode::Unauthenticated => {
            "Authentication required. Run 'muakctl auth' to access this resource on the server."
        }
        TonicCode::PermissionDenied => "Permission denied. You don't have access to this resource.",
        TonicCode::Unavailable => "Server unavailable. Check if the server is running.",
        TonicCode::DeadlineExceeded => "Request timed out.",
        TonicCode::Ok
        | TonicCode::Cancelled
        | TonicCode::Unknown
        | TonicCode::InvalidArgument
        | TonicCode::NotFound
        | TonicCode::AlreadyExists
        | TonicCode::ResourceExhausted
        | TonicCode::FailedPrecondition
        | TonicCode::Aborted
        | TonicCode::OutOfRange
        | TonicCode::Unimplemented
        | TonicCode::Internal
        | TonicCode::DataLoss => status.message(),
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Error as AnyhowError;
    use api::error::{ApiError, Code};

    #[test]
    fn context_wrapped_api_errors_map_expected_messages() {
        // ARRANGE
        let cases = [
            (
                ApiError::new(Code::NotInstalled, "ignored detail"),
                "Server not installed. Run 'muakctl install --config <path>' to set up.",
            ),
            (
                ApiError::unauthenticated("certificate required"),
                "Authentication required. Run 'muakctl auth' to access this resource on the server.",
            ),
            (
                ApiError::permission_denied("denied"),
                "Permission denied. You don't have access to this resource.",
            ),
            (
                ApiError::unavailable("backend down"),
                "Server unavailable. Check if the server is running.",
            ),
            (ApiError::timeout("slow"), "Request timed out."),
            (ApiError::invalid_request("bad input"), "bad input"),
        ];

        // ACT & ASSERT
        for (error, expected) in cases {
            let wrapped = AnyhowError::new(error).context("outer context");
            assert_eq!(super::status_message(&wrapped), expected);
        }
    }
}
