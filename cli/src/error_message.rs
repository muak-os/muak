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

#[cfg(test)]
mod tests {
    use api::error::{ApiError, Code};

    use super::status_message;

    #[test]
    fn context_wrapped_api_errors_map_every_code() {
        // ARRANGE
        let cases = [
            (
                Code::NotInstalled,
                "detail",
                "Server not installed. Run 'muakctl install --config <path>' to set up.",
            ),
            (
                Code::Unauthenticated,
                "detail",
                "Authentication required. Run 'muakctl auth' to access this resource on the server.",
            ),
            (
                Code::PermissionDenied,
                "detail",
                "Permission denied. You don't have access to this resource.",
            ),
            (
                Code::Unavailable,
                "detail",
                "Server unavailable. Check if the server is running.",
            ),
            (Code::Timeout, "detail", "Request timed out."),
            (Code::InvalidRequest, "bad input", "bad input"),
            (Code::NotFound, "missing", "missing"),
            (Code::MethodNotAllowed, "wrong method", "wrong method"),
            (Code::AlreadyExists, "duplicate", "duplicate"),
            (Code::Conflict, "conflict", "conflict"),
            (Code::FailedPrecondition, "precondition", "precondition"),
            (Code::RequestTooLarge, "too large", "too large"),
            (Code::UnsupportedMediaType, "media type", "media type"),
            (Code::Unimplemented, "unimplemented", "unimplemented"),
            (Code::Internal, "internal", "internal"),
        ];

        // ACT & ASSERT
        for (code, message, expected) in cases {
            let error = ApiError::new(code, message);
            let wrapped = anyhow::Error::new(error).context("outer context");
            assert_eq!(status_message(&wrapped), expected, "code {code:?}");
        }
    }

    #[test]
    fn non_api_errors_keep_the_context_chain() {
        // ARRANGE
        let error = anyhow::anyhow!("plain failure").context("outer context");

        // ACT
        let message = status_message(&error);

        // ASSERT
        assert_eq!(message, "outer context: plain failure");
    }
}
