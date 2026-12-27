//! HTTP handlers for the CSR lifecycle.

use api::auth::{
    ApproveCsrRequest, ApproveCsrResponse, CsrState, PendingCsr, PendingCsrs, SubmitCsrRequest,
    SubmitCsrResponse,
};
use api::error::ApiError;
use api_http::body::Body;
use config::permission::Permission;
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};

use crate::enrollment;

pub(crate) async fn submit(req: Request<Incoming>) -> Result<Response<Body>, ApiError> {
    let request: SubmitCsrRequest = api_http::json::read(req).await?;
    let fingerprint = csr_fingerprint(&request.csr_pem)?;

    let authorized = enrollment::users::is_authorized(&fingerprint)
        .map_err(|error| ApiError::internal(format!("Failed to check authorization: {error}")))?;
    if authorized {
        return Err(ApiError::already_exists(
            "A certificate with this fingerprint is already authorized",
        ));
    }

    if enrollment::pending::exists(&fingerprint) {
        println!(
            "CSR already pending: {}",
            fingerprint.get(..16).unwrap_or_default()
        );

        return api_http::json::response(StatusCode::CREATED, &SubmitCsrResponse { fingerprint });
    }

    match enrollment::pending::store(&fingerprint, &request.csr_pem).await {
        Ok(()) => {}
        Err(error) if enrollment::pending::is_duplicate(&error) => {
            return Err(ApiError::already_exists(
                "A CSR with this fingerprint is already pending",
            ));
        }
        Err(error) => {
            return Err(ApiError::internal(format!("Failed to store CSR: {error}")));
        }
    }

    println!(
        "CSR submitted: {}",
        fingerprint.get(..16).unwrap_or_default()
    );

    api_http::json::response(StatusCode::CREATED, &SubmitCsrResponse { fingerprint })
}

pub(crate) fn status(fingerprint: &str) -> Result<Response<Body>, ApiError> {
    let revoked = enrollment::users::is_revoked(fingerprint)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    let staged = if revoked {
        None
    } else {
        enrollment::staging::load(fingerprint).ok()
    };
    let server_name =
        config::system::try_config().map_or_default(|config| config.host.name.clone());
    let state = build_state(
        revoked,
        staged,
        enrollment::pending::exists(fingerprint),
        server_name,
    );

    api_http::json::response(StatusCode::OK, &state)
}

pub(crate) async fn list() -> Result<Response<Body>, ApiError> {
    let pending = enrollment::pending::list()
        .await
        .map_err(|error| ApiError::internal(format!("Failed to list pending CSRs: {error}")))?;

    let csrs = pending
        .into_iter()
        .map(|csr| PendingCsr {
            fingerprint: csr.fingerprint,
            submitted_at: csr.submitted_at,
        })
        .collect();

    api_http::json::response(StatusCode::OK, &PendingCsrs { csrs })
}

pub(crate) async fn approve(
    fingerprint: &str,
    req: Request<Incoming>,
) -> Result<Response<Body>, ApiError> {
    let request: ApproveCsrRequest = api_http::json::read(req).await?;

    approve_request(fingerprint, &request).await
}

async fn approve_request(
    fingerprint: &str,
    request: &ApproveCsrRequest,
) -> Result<Response<Body>, ApiError> {
    let permissions = expanded_permissions(&request.permissions)?;

    if !enrollment::pending::exists(fingerprint) {
        return Err(ApiError::not_found("CSR not found"));
    }

    let csr_pem = enrollment::pending::read(fingerprint)
        .await
        .map_err(|error| ApiError::internal(format!("Failed to read CSR: {error}")))?;

    let (cert_pem, cert_fingerprint) =
        tokio::task::spawn_blocking(move || enrollment::csr::sign(&csr_pem))
            .await
            .map_err(|error| ApiError::internal(format!("Task failed: {error}")))?
            .map_err(|error| ApiError::internal(format!("Failed to sign CSR: {error}")))?;

    enrollment::staging::store(fingerprint, &cert_pem)
        .await
        .map_err(|error| ApiError::internal(format!("Failed to store certificate: {error}")))?;

    if let Err(error) = enrollment::users::add(&cert_fingerprint, permissions) {
        let _removed = enrollment::staging::remove(fingerprint).await;

        return Err(ApiError::internal(format!(
            "Failed to update auth config: {error}"
        )));
    }

    enrollment::pending::remove(fingerprint).await;

    println!(
        "CSR approved: {} -> {}",
        fingerprint.get(..16).unwrap_or_default(),
        cert_fingerprint.get(..16).unwrap_or_default()
    );

    api_http::json::response(StatusCode::OK, &ApproveCsrResponse { cert_pem })
}

fn csr_fingerprint(csr_pem: &str) -> Result<String, ApiError> {
    enrollment::csr::fingerprint(csr_pem)
        .map_err(|error| ApiError::invalid_request(format!("Invalid CSR: {error}")))
}

fn build_state(
    revoked: bool,
    staged: Option<(String, String)>,
    pending: bool,
    server_name: String,
) -> CsrState {
    if revoked {
        return CsrState::Rejected;
    }
    if let Some((ca_pem, cert_pem)) = staged {
        return CsrState::Approved {
            cert_pem,
            ca_pem,
            server_name,
        };
    }
    if pending {
        return CsrState::Pending;
    }

    CsrState::NotFound
}

fn expanded_permissions(patterns: &[String]) -> Result<Vec<Permission>, ApiError> {
    enrollment::users::expand_permissions(patterns)
        .map_err(|error| ApiError::invalid_request(error.to_string()))
}

#[cfg(test)]
mod tests {
    use api::auth::CsrState;
    use api::error::Code;

    use super::*;

    #[test]
    fn csr_state_covers_every_variant() {
        // ARRANGE
        let staged = Some(("ca".to_owned(), "cert".to_owned()));

        // ACT
        let approved = build_state(false, staged, false, "muak".to_owned());
        let pending = build_state(false, None, true, "muak".to_owned());
        let rejected = build_state(true, None, true, "muak".to_owned());
        let missing = build_state(false, None, false, "muak".to_owned());

        // ASSERT
        assert_eq!(
            approved,
            CsrState::Approved {
                cert_pem: "cert".to_owned(),
                ca_pem: "ca".to_owned(),
                server_name: "muak".to_owned(),
            }
        );
        assert_eq!(pending, CsrState::Pending);
        assert_eq!(rejected, CsrState::Rejected);
        assert_eq!(missing, CsrState::NotFound);
    }

    #[test]
    fn invalid_csr_is_an_invalid_request() {
        // ARRANGE
        let invalid = "not a csr";

        // ACT
        let error = csr_fingerprint(invalid).expect_err("invalid CSR must fail");

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert!(error.message().contains("Invalid CSR"));
    }

    #[test]
    fn invalid_permission_pattern_is_an_invalid_request() {
        // ARRANGE
        let patterns = ["not:a:permission".to_owned()];

        // ACT
        let error = expanded_permissions(&patterns).expect_err("invalid permission must fail");

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
    }

    #[test]
    fn valid_permission_patterns_expand() {
        // ARRANGE
        let patterns = ["admin".to_owned()];

        // ACT
        let expanded = expanded_permissions(&patterns).expect("admin permission must expand");

        // ASSERT
        assert_eq!(expanded, [Permission::Admin]);
    }

    #[tokio::test]
    async fn invalid_permissions_are_rejected_before_staging_a_certificate() {
        // ARRANGE
        let fingerprint = "not-a-pending-fingerprint";
        let request = ApproveCsrRequest {
            permissions: vec!["not:a:permission".to_owned()],
        };

        // ACT
        let error = approve_request(fingerprint, &request)
            .await
            .err()
            .expect("invalid permissions must be rejected");

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert!(!enrollment::pending::exists(fingerprint));
    }

    #[tokio::test]
    async fn valid_permissions_still_check_for_the_pending_csr() {
        // ARRANGE
        let fingerprint = "not-a-pending-fingerprint";
        let request = ApproveCsrRequest {
            permissions: vec!["admin".to_owned()],
        };

        // ACT
        let error = approve_request(fingerprint, &request)
            .await
            .err()
            .expect("missing pending CSR must be rejected");

        // ASSERT
        assert_eq!(error.code(), Code::NotFound);
        assert!(!enrollment::pending::exists(fingerprint));
    }
}
