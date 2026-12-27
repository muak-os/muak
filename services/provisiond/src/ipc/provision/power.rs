//! HTTP handlers for reset, reboot, and shutdown.

use anyhow::Error as AnyhowError;
use api::error::ApiError;
use api_http::body::Body;
use hyper::Response;
use tokio::task::JoinError;

use crate::{power, reset};

pub(crate) async fn factory_reset() -> Result<Response<Body>, ApiError> {
    let result = tokio::task::spawn_blocking(reset::factory_restore).await;
    let response = reset_response(result)?;
    power::reboot(1);

    Ok(response)
}

pub(crate) fn reboot() -> Response<Body> {
    power::reboot(1);

    api_http::json::no_content()
}

pub(crate) fn shutdown() -> Response<Body> {
    power::poweroff(1);

    api_http::json::no_content()
}

fn reset_response(
    result: Result<Result<(), AnyhowError>, JoinError>,
) -> Result<Response<Body>, ApiError> {
    match result {
        Ok(Ok(())) => Ok(api_http::json::no_content()),
        Ok(Err(error)) => Err(ApiError::internal(format!("{error:#}"))),
        Err(error) => Err(ApiError::internal(format!("Task panicked: {error}"))),
    }
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

    #[test]
    fn reset_response_maps_success_and_failure() {
        // ARRANGE
        let success: Result<Result<(), AnyhowError>, JoinError> = Ok(Ok(()));
        let failure: Result<Result<(), AnyhowError>, JoinError> =
            Ok(Err(anyhow::anyhow!("partition busy")));

        // ACT
        let response = reset_response(success).expect("reset success");
        let Err(error) = reset_response(failure) else {
            panic!("reset failure must error");
        };

        // ASSERT
        assert_eq!(response.status().as_u16(), 204);
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("partition busy"));
    }

    #[tokio::test(start_paused = true)]
    async fn power_endpoints_return_no_content() {
        // ARRANGE
        // Paused time keeps the scheduled power action pending.

        // ACT
        let reboot_response = reboot();
        let shutdown_response = shutdown();

        // ASSERT
        assert_eq!(reboot_response.status().as_u16(), 204);
        assert_eq!(shutdown_response.status().as_u16(), 204);
    }
}
