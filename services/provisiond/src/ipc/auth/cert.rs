//! gRPC handlers for issued certificates.

use tonic::{Response, Status};

use super::super::proto::auth::{
    AckEnrollmentRequest, AckEnrollmentResponse, RevokeCertRequest, RevokeCertResponse,
};
use crate::enrollment;

pub(super) fn revoke(request: RevokeCertRequest) -> Result<Response<RevokeCertResponse>, Status> {
    let fingerprint = request.fingerprint;

    enrollment::users::revoke(&fingerprint)
        .map_err(|error| Status::internal(format!("Failed to revoke certificate: {error}")))?;

    println!(
        "Certificate revoked: {}",
        fingerprint.get(..16).unwrap_or_default()
    );

    Ok(Response::new(RevokeCertResponse {}))
}

pub(super) async fn ack(
    request: AckEnrollmentRequest,
) -> Result<Response<AckEnrollmentResponse>, Status> {
    let fingerprint = request.fingerprint;

    enrollment::staging::remove(&fingerprint)
        .await
        .map_err(|error| Status::internal(format!("Failed to cleanup staging cert: {error}")))?;

    println!(
        "Enrollment acknowledged: {}",
        fingerprint.get(..16).unwrap_or_default()
    );

    Ok(Response::new(AckEnrollmentResponse {}))
}
