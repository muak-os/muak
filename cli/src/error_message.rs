use tui::console::Console;

// Handles and displays errors with user-friendly messages.
pub(super) fn handle_error(error: &anyhow::Error, console: &Console) {
    let message = status_message(error);
    drop(console.error(&message));
}

// Resolves the user-facing error message from the error chain.
fn status_message(error: &anyhow::Error) -> String {
    if let Some(api_error) = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<api::error::ApiError>())
    {
        return api_status_message(api_error);
    }
    if let Some(status) = error.downcast_ref::<tonic::Status>() {
        return legacy_status_message(status).to_owned();
    }

    format!("{error:#}")
}

// Maps a typed API error to a user-facing message.
fn api_status_message(error: &api::error::ApiError) -> String {
    use api::error::Code;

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
fn legacy_status_message(status: &tonic::Status) -> &str {
    match status.code() {
        tonic::Code::Unauthenticated => {
            "Authentication required. Run 'muakctl auth' to access this resource on the server."
        }
        tonic::Code::PermissionDenied => {
            "Permission denied. You don't have access to this resource."
        }
        tonic::Code::Unavailable => "Server unavailable. Check if the server is running.",
        tonic::Code::DeadlineExceeded => "Request timed out.",
        tonic::Code::Ok
        | tonic::Code::Cancelled
        | tonic::Code::Unknown
        | tonic::Code::InvalidArgument
        | tonic::Code::NotFound
        | tonic::Code::AlreadyExists
        | tonic::Code::ResourceExhausted
        | tonic::Code::FailedPrecondition
        | tonic::Code::Aborted
        | tonic::Code::OutOfRange
        | tonic::Code::Unimplemented
        | tonic::Code::Internal
        | tonic::Code::DataLoss => status.message(),
    }
}

#[cfg(test)]
mod tests {
    use api::error::{ApiError, Code};

    use super::status_message;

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
            let wrapped = anyhow::Error::new(error).context("outer context");
            assert_eq!(status_message(&wrapped), expected);
        }
    }
}
