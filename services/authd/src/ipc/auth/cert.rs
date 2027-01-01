//! HTTP handlers for issued certificates.

use anyhow::Result as AnyhowResult;
use api::error::ApiError;
use api_http::body::Body;
use hyper::Response;

use crate::enrollment;

pub(crate) fn revoke(fingerprint: &str) -> Result<Response<Body>, ApiError> {
    let result = enrollment::users::revoke(fingerprint);
    let response = finish(result, "Failed to revoke certificate")?;

    println!(
        "Certificate revoked: {}",
        fingerprint.get(..16).unwrap_or_default()
    );

    Ok(response)
}

pub(crate) async fn ack(fingerprint: &str) -> Result<Response<Body>, ApiError> {
    let result = enrollment::staging::remove(fingerprint).await;
    let response = finish(result, "Failed to cleanup staging cert")?;

    println!(
        "Enrollment acknowledged: {}",
        fingerprint.get(..16).unwrap_or_default()
    );

    Ok(response)
}

fn finish(result: AnyhowResult<()>, context: &str) -> Result<Response<Body>, ApiError> {
    result
        .map(|()| api_http::json::no_content())
        .map_err(|error| ApiError::internal(format!("{context}: {error}")))
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

    #[test]
    fn finish_returns_no_content_on_success() {
        // ARRANGE
        let result: AnyhowResult<()> = Ok(());

        // ACT
        let response = finish(result, "context").expect("success response");

        // ASSERT
        assert_eq!(response.status().as_u16(), 204);
        assert!(matches!(response.into_body(), Body::Empty));
    }

    #[test]
    fn finish_maps_failures_to_internal() {
        // ARRANGE
        let result: AnyhowResult<()> = Err(anyhow::anyhow!("disk full"));

        // ACT
        let Err(error) = finish(result, "Failed to revoke") else {
            panic!("failure must error");
        };

        // ASSERT
        assert_eq!(error.code(), Code::Internal);
        assert!(error.message().contains("Failed to revoke"));
        assert!(error.message().contains("disk full"));
    }
}
