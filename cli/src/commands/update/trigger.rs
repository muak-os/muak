//! Update apply trigger.

use core::time::Duration;

use api::error::{ApiError, Code};
use api::route::Method;
use tokio::time::Instant;

use crate::client::connection::Session;

/// Default timeout covering apply request headers and response body.
pub(crate) const APPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Classification of the update trigger response.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The apply endpoint returned a 2xx response.
    Success,
    /// The connection ended before a complete HTTP response arrived.
    AssumeReboot(String),
    /// The server returned a non-success HTTP API error.
    Failed(ApiError),
}

/// Sends the apply request and classifies the result by response receipt.
pub async fn trigger(session: &Session, update_id: &str, timeout: Duration) -> Outcome {
    let start = Instant::now();
    let remaining = || timeout.saturating_sub(start.elapsed());
    let path = format!("/v1/updates/{update_id}/apply");
    let request = match api_http::client::empty_request(Method::Post, &path) {
        Ok(request) => request,
        Err(error) => return Outcome::Failed(error),
    };

    let mut client = match tokio::time::timeout(remaining(), session.connect()).await {
        Err(_elapsed) => return Outcome::AssumeReboot("timed out".to_owned()),
        Ok(Err(error)) => return Outcome::AssumeReboot(format!("{error:#}")),
        Ok(Ok(client)) => client,
    };

    let response = match tokio::time::timeout(remaining(), client.send(request)).await {
        Err(_elapsed) => return Outcome::AssumeReboot("timed out".to_owned()),
        Ok(Err(error)) => return Outcome::AssumeReboot(transport_detail(&error)),
        Ok(Ok(response)) => response,
    };

    let status = response.status();
    let body = tokio::time::timeout(remaining(), api_http::json::expect_empty(response)).await;

    if status.is_success() {
        return match body {
            Ok(Ok(())) => Outcome::Success,
            Ok(Err(error)) => Outcome::Failed(error),
            Err(_elapsed) => Outcome::AssumeReboot("timed out".to_owned()),
        };
    }

    match body {
        Ok(Err(error)) => Outcome::Failed(error),
        Ok(Ok(())) => Outcome::Failed(status_error(status.as_u16())),
        Err(_elapsed) => Outcome::Failed(status_error(status.as_u16())),
    }
}

/// Progress line shown when the trigger connection ended and the machine may be rebooting.
pub(crate) fn reboot_notice(detail: &str) -> String {
    format!("Update trigger connection ended ({detail}); the machine may be rebooting")
}

/// Error message for a trigger the server definitely rejected.
pub(crate) fn failure_message(error: &ApiError) -> String {
    let detail = transport_detail(error);

    format!("Update trigger failed ({detail})")
}

fn status_error(status: u16) -> ApiError {
    ApiError::new(Code::from_http_status(status), format!("HTTP {status}"))
}

fn transport_detail(error: &ApiError) -> String {
    if error.message().is_empty() {
        format!("{:?}", error.code())
    } else {
        format!("{:?}: {}", error.code(), error.message())
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use api::error::{ApiError, Code};

    use super::*;

    #[test]
    fn apply_timeout_is_ten_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(APPLY_TIMEOUT, Duration::from_secs(10));
    }

    #[test]
    fn messages_carry_api_error_code_and_message() {
        // ARRANGE
        let error = ApiError::permission_denied("not allowed");
        let timeout = ApiError::timeout("");
        let fallback = status_error(503);

        // ACT
        let failed = failure_message(&error);
        let notice = reboot_notice(&transport_detail(&timeout));

        // ASSERT
        assert!(failed.contains("PermissionDenied"));
        assert!(failed.contains("not allowed"));
        assert!(notice.contains("rebooting"));
        assert!(notice.contains("Timeout"));
        assert_eq!(fallback.code(), Code::Unavailable);
        assert_eq!(fallback.message(), "HTTP 503");
    }
}
