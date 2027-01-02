//! HTTP handler for factory reset.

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
}
