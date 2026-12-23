//! gRPC handlers for the CSR lifecycle.

use tonic::{Response, Status};

use super::super::proto::auth::get_csr_status_response::Status as CsrStatus;
use super::super::proto::auth::{
    ApproveCsrRequest, ApproveCsrResponse, GetCsrStatusRequest, GetCsrStatusResponse,
    ListPendingCsrsResponse, PendingCsr, SubmitCsrRequest, SubmitCsrResponse,
};
use crate::enrollment;

pub(super) async fn submit(
    request: SubmitCsrRequest,
) -> Result<Response<SubmitCsrResponse>, Status> {
    let fingerprint = enrollment::csr::fingerprint(&request.csr_pem)
        .map_err(|error| Status::invalid_argument(format!("Invalid CSR: {error}")))?;

    let authorized = enrollment::users::is_authorized(&fingerprint)
        .map_err(|error| Status::internal(format!("Failed to check authorization: {error}")))?;
    if authorized {
        return Err(Status::already_exists(
            "A certificate with this fingerprint is already authorized",
        ));
    }

    if enrollment::pending::exists(&fingerprint) {
        println!(
            "CSR already pending: {}",
            fingerprint.get(..16).unwrap_or_default()
        );
        return Ok(Response::new(SubmitCsrResponse { fingerprint }));
    }

    match enrollment::pending::store(&fingerprint, &request.csr_pem).await {
        Ok(()) => {}
        Err(error) if enrollment::pending::is_duplicate(&error) => {
            return Err(Status::already_exists(
                "A CSR with this fingerprint is already pending",
            ));
        }
        Err(error) => {
            return Err(Status::internal(format!("Failed to store CSR: {error}")));
        }
    }

    println!(
        "CSR submitted: {}",
        fingerprint.get(..16).unwrap_or_default()
    );

    Ok(Response::new(SubmitCsrResponse { fingerprint }))
}

pub(super) fn status(
    request: GetCsrStatusRequest,
) -> Result<Response<GetCsrStatusResponse>, Status> {
    let fingerprint = request.fingerprint;

    let revoked = enrollment::users::is_revoked(&fingerprint)
        .map_err(|error| Status::internal(error.to_string()))?;
    if revoked {
        return Ok(Response::new(without_material(CsrStatus::Rejected)));
    }

    if let Ok((ca_pem, cert_pem)) = enrollment::staging::load(&fingerprint) {
        let server_name =
            config::system::try_config().map_or_default(|config| config.host.name.clone());

        return Ok(Response::new(GetCsrStatusResponse {
            status: CsrStatus::Approved.into(),
            cert_pem,
            ca_pem,
            server_name,
        }));
    }

    if enrollment::pending::exists(&fingerprint) {
        return Ok(Response::new(without_material(CsrStatus::Pending)));
    }

    Ok(Response::new(without_material(CsrStatus::NotFound)))
}

pub(super) async fn list() -> Result<Response<ListPendingCsrsResponse>, Status> {
    let pending = enrollment::pending::list()
        .await
        .map_err(|error| Status::internal(format!("Failed to list pending CSRs: {error}")))?;

    let csrs = pending
        .into_iter()
        .map(|csr| PendingCsr {
            fingerprint: csr.fingerprint,
            submitted_at: csr.submitted_at,
        })
        .collect();

    Ok(Response::new(ListPendingCsrsResponse { csrs }))
}

pub(super) async fn approve(
    request: ApproveCsrRequest,
) -> Result<Response<ApproveCsrResponse>, Status> {
    let fingerprint = request.fingerprint;

    if !enrollment::pending::exists(&fingerprint) {
        return Err(Status::not_found("CSR not found"));
    }

    let csr_pem = enrollment::pending::read(&fingerprint)
        .await
        .map_err(|error| Status::internal(format!("Failed to read CSR: {error}")))?;

    let (cert_pem, cert_fingerprint) =
        tokio::task::spawn_blocking(move || enrollment::csr::sign(&csr_pem))
            .await
            .map_err(|error| Status::internal(format!("Task failed: {error}")))?
            .map_err(|error| Status::internal(format!("Failed to sign CSR: {error}")))?;

    enrollment::staging::store(&fingerprint, &cert_pem)
        .await
        .map_err(|error| Status::internal(format!("Failed to store certificate: {error}")))?;

    let permissions = enrollment::users::expand_permissions(&request.permissions)
        .map_err(|error| Status::invalid_argument(error.to_string()))?;

    enrollment::users::add(&cert_fingerprint, permissions)
        .map_err(|error| Status::internal(format!("Failed to update auth config: {error}")))?;

    enrollment::pending::remove(&fingerprint).await;

    println!(
        "CSR approved: {} -> {}",
        fingerprint.get(..16).unwrap_or_default(),
        cert_fingerprint.get(..16).unwrap_or_default()
    );

    Ok(Response::new(ApproveCsrResponse { cert_pem }))
}

fn without_material(status: CsrStatus) -> GetCsrStatusResponse {
    GetCsrStatusResponse {
        status: status.into(),
        cert_pem: String::new(),
        ca_pem: String::new(),
        server_name: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_material_clears_credentials() {
        // ARRANGE
        let status = CsrStatus::Pending;

        // ACT
        let response = without_material(status);

        // ASSERT
        assert_eq!(response.status, i32::from(CsrStatus::Pending));
        assert_eq!(response.cert_pem, "");
        assert_eq!(response.ca_pem, "");
        assert_eq!(response.server_name, "");
    }
}
