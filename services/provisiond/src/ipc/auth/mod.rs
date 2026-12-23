//! `AuthService` gRPC transport for mTLS certificate enrollment and management.

mod cert;
mod csr;
mod users;

use tonic::{Request, Response, Status};

use super::proto::auth::auth_service_server::{AuthService, AuthServiceServer};
use super::proto::auth::{
    AckEnrollmentRequest, AckEnrollmentResponse, ApproveCsrRequest, ApproveCsrResponse,
    GetCsrStatusRequest, GetCsrStatusResponse, ListPendingCsrsRequest, ListPendingCsrsResponse,
    ListUsersRequest, ListUsersResponse, RevokeCertRequest, RevokeCertResponse, SubmitCsrRequest,
    SubmitCsrResponse,
};

pub(crate) struct ServiceImpl;

#[tonic::async_trait]
impl AuthService for ServiceImpl {
    async fn submit_csr(
        &self,
        request: Request<SubmitCsrRequest>,
    ) -> Result<Response<SubmitCsrResponse>, Status> {
        csr::submit(request.into_inner()).await
    }

    async fn get_csr_status(
        &self,
        request: Request<GetCsrStatusRequest>,
    ) -> Result<Response<GetCsrStatusResponse>, Status> {
        csr::status(request.into_inner())
    }

    async fn list_pending_csrs(
        &self,
        _request: Request<ListPendingCsrsRequest>,
    ) -> Result<Response<ListPendingCsrsResponse>, Status> {
        csr::list().await
    }

    async fn approve_csr(
        &self,
        request: Request<ApproveCsrRequest>,
    ) -> Result<Response<ApproveCsrResponse>, Status> {
        csr::approve(request.into_inner()).await
    }

    async fn revoke_cert(
        &self,
        request: Request<RevokeCertRequest>,
    ) -> Result<Response<RevokeCertResponse>, Status> {
        cert::revoke(request.into_inner())
    }

    async fn list_users(
        &self,
        _request: Request<ListUsersRequest>,
    ) -> Result<Response<ListUsersResponse>, Status> {
        users::list()
    }

    async fn ack_enrollment(
        &self,
        request: Request<AckEnrollmentRequest>,
    ) -> Result<Response<AckEnrollmentResponse>, Status> {
        cert::ack(request.into_inner()).await
    }
}

/// Creates the `AuthService` gRPC server.
pub(crate) fn service() -> AuthServiceServer<ServiceImpl> {
    AuthServiceServer::new(ServiceImpl)
}
