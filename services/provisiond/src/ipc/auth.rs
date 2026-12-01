//! `AuthService` implementation for mTLS certificate enrollment and management.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;
use fs_atomic_linux::{AllowOverwrite, AtomicError, AtomicFile, DisallowOverwrite};
use pki::{csr, pem};
use tokio::fs;
use tonic::{Request, Response, Status};

use super::proto::auth::auth_service_server::{AuthService, AuthServiceServer};
use super::proto::auth::get_csr_status_response::Status as CsrStatus;
use super::proto::auth::{
    AckEnrollmentRequest, AckEnrollmentResponse, ApproveCsrRequest, ApproveCsrResponse,
    AuthorizedUser, GetCsrStatusRequest, GetCsrStatusResponse, ListPendingCsrsRequest,
    ListPendingCsrsResponse, ListUsersRequest, ListUsersResponse, PendingCsr, RevokeCertRequest,
    RevokeCertResponse, SubmitCsrRequest, SubmitCsrResponse,
};
use crate::secrets::SECRETS_DIR;

pub(crate) struct ServiceImpl;

#[tonic::async_trait]
impl AuthService for ServiceImpl {
    async fn submit_csr(
        &self,
        request: Request<SubmitCsrRequest>,
    ) -> Result<Response<SubmitCsrResponse>, Status> {
        let req = request.into_inner();

        let fingerprint = csr::compute_fingerprint(&req.csr_pem)
            .map_err(|e| Status::invalid_argument(format!("Invalid CSR: {e}")))?;

        let already_authorized = is_user_authorized(&fingerprint)
            .map_err(|error| Status::internal(format!("Failed to check authorization: {error}")))?;
        if already_authorized {
            return Err(Status::already_exists(
                "A certificate with this fingerprint is already authorized",
            ));
        }

        let pending_path = pending_csr_path(&fingerprint);
        if pending_path.exists() {
            println!(
                "CSR already pending: {}",
                fingerprint.get(..16).unwrap_or_default()
            );
            return Ok(Response::new(SubmitCsrResponse { fingerprint }));
        }

        match store_pending_csr(&fingerprint, &req.csr_pem).await {
            Ok(()) => {}
            Err(error) if is_duplicate_error(&error) => {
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

    async fn get_csr_status(
        &self,
        request: Request<GetCsrStatusRequest>,
    ) -> Result<Response<GetCsrStatusResponse>, Status> {
        let fingerprint = request.into_inner().fingerprint;

        let revoked = match config::auth::try_current() {
            Ok(auth) => auth.is_some_and(|auth| auth.revoked.contains(&fingerprint)),
            Err(error) => {
                return Err(Status::internal(format!(
                    "Failed to reload auth config: {error}"
                )));
            }
        };

        if revoked {
            return Ok(Response::new(GetCsrStatusResponse {
                status: CsrStatus::Rejected.into(),
                cert_pem: String::new(),
                ca_pem: String::new(),
                server_name: String::new(),
            }));
        }

        if let Ok((ca_pem, cert_pem)) = load_staging_cert(&fingerprint) {
            let server_name =
                config::system::try_config().map_or_default(|config| config.host.name.clone());

            return Ok(Response::new(GetCsrStatusResponse {
                status: CsrStatus::Approved.into(),
                cert_pem,
                ca_pem,
                server_name,
            }));
        }

        let pending_path = pending_csr_path(&fingerprint);
        if pending_path.exists() {
            return Ok(Response::new(GetCsrStatusResponse {
                status: CsrStatus::Pending.into(),
                cert_pem: String::new(),
                ca_pem: String::new(),
                server_name: String::new(),
            }));
        }

        Ok(Response::new(GetCsrStatusResponse {
            status: CsrStatus::NotFound.into(),
            cert_pem: String::new(),
            ca_pem: String::new(),
            server_name: String::new(),
        }))
    }

    async fn list_pending_csrs(
        &self,
        _request: Request<ListPendingCsrsRequest>,
    ) -> Result<Response<ListPendingCsrsResponse>, Status> {
        let csrs = list_pending_csrs()
            .await
            .map_err(|e| Status::internal(format!("Failed to list pending CSRs: {e}")))?;

        Ok(Response::new(ListPendingCsrsResponse { csrs }))
    }

    async fn approve_csr(
        &self,
        request: Request<ApproveCsrRequest>,
    ) -> Result<Response<ApproveCsrResponse>, Status> {
        let req = request.into_inner();
        let fingerprint = req.fingerprint;
        let permissions: Vec<String> = req.permissions;

        let pending_path = pending_csr_path(&fingerprint);
        if !pending_path.exists() {
            return Err(Status::not_found("CSR not found"));
        }

        let csr_pem = fs::read_to_string(&pending_path)
            .await
            .map_err(|e| Status::internal(format!("Failed to read CSR: {e}")))?;

        let (cert_pem, cert_fingerprint) =
            tokio::task::spawn_blocking(move || sign_pending_csr(&csr_pem))
                .await
                .map_err(|e| Status::internal(format!("Task failed: {e}")))?
                .map_err(|e| Status::internal(format!("Failed to sign CSR: {e}")))?;

        store_staging_cert(&fingerprint, &cert_pem)
            .await
            .map_err(|e| Status::internal(format!("Failed to store certificate: {e}")))?;

        let parsed_permissions: Vec<config::permission::Permission> = {
            let mut perms = Vec::new();
            for pattern in &permissions {
                match config::permission::Permission::expand_pattern(pattern) {
                    Ok(expanded) => perms.extend(expanded),
                    Err(e) => return Err(Status::invalid_argument(e)),
                }
            }
            perms
        };

        add_user_to_auth(&cert_fingerprint, parsed_permissions)
            .map_err(|e| Status::internal(format!("Failed to update auth config: {e}")))?;

        let _removed = fs::remove_file(&pending_path).await;

        println!(
            "CSR approved: {} -> {}",
            fingerprint.get(..16).unwrap_or_default(),
            cert_fingerprint.get(..16).unwrap_or_default()
        );

        Ok(Response::new(ApproveCsrResponse { cert_pem }))
    }

    async fn revoke_cert(
        &self,
        request: Request<RevokeCertRequest>,
    ) -> Result<Response<RevokeCertResponse>, Status> {
        let fingerprint = request.into_inner().fingerprint;

        revoke_user(&fingerprint)
            .map_err(|e| Status::internal(format!("Failed to revoke certificate: {e}")))?;

        println!(
            "Certificate revoked: {}",
            fingerprint.get(..16).unwrap_or_default()
        );

        Ok(Response::new(RevokeCertResponse {}))
    }

    async fn list_users(
        &self,
        _request: Request<ListUsersRequest>,
    ) -> Result<Response<ListUsersResponse>, Status> {
        let auth = match config::auth::try_current() {
            Ok(Some(auth)) => auth,
            Ok(None) => {
                return Err(Status::failed_precondition(
                    "System not installed - auth config not available",
                ));
            }
            Err(error) => {
                return Err(Status::internal(format!(
                    "Failed to reload auth config: {error}"
                )));
            }
        };

        let users: Vec<AuthorizedUser> = auth
            .users
            .iter()
            .map(|user| AuthorizedUser {
                fingerprint: user.fingerprint.clone(),
                permissions: config::permission::collapse(&user.permissions),
            })
            .collect();

        let revoked_fingerprints = auth.revoked.clone();

        Ok(Response::new(ListUsersResponse {
            users,
            revoked_fingerprints,
        }))
    }

    async fn ack_enrollment(
        &self,
        request: Request<AckEnrollmentRequest>,
    ) -> Result<Response<AckEnrollmentResponse>, Status> {
        let fingerprint = request.into_inner().fingerprint;

        let cert_path = staging_cert_path(&fingerprint);
        if cert_path.exists() {
            fs::remove_file(&cert_path)
                .await
                .map_err(|e| Status::internal(format!("Failed to cleanup staging cert: {e}")))?;
        }

        println!(
            "Enrollment acknowledged: {}",
            fingerprint.get(..16).unwrap_or_default()
        );

        Ok(Response::new(AckEnrollmentResponse {}))
    }
}

fn pending_dir() -> PathBuf {
    Path::new(SECRETS_DIR).join("pending")
}

fn staging_dir() -> PathBuf {
    Path::new(SECRETS_DIR).join("staging")
}

fn ca_cert_path() -> PathBuf {
    Path::new(SECRETS_DIR).join("ca.crt")
}

fn epoch_seconds_string(timestamp: std::time::SystemTime) -> String {
    timestamp
        .duration_since(std::time::UNIX_EPOCH)
        .map_or_default(|duration| duration.as_secs().to_string())
}

fn ca_key_path() -> PathBuf {
    Path::new(SECRETS_DIR).join("ca.key")
}

pub(crate) fn service() -> AuthServiceServer<ServiceImpl> {
    AuthServiceServer::new(ServiceImpl)
}

/// Returns the path for a pending CSR.
fn pending_csr_path(fingerprint: &str) -> PathBuf {
    pending_dir().join(format!("{fingerprint}.pem"))
}

/// Stores a pending CSR to disk.
async fn store_pending_csr(fingerprint: &str, csr_pem: &str) -> Result<()> {
    let dir = pending_dir();
    let path = pending_csr_path(fingerprint);
    let csr = csr_pem.to_owned();

    tokio::task::spawn_blocking(move || -> Result<()> {
        std::fs::create_dir_all(&dir)?;
        AtomicFile::new(&path, DisallowOverwrite).write(|file| file.write_all(csr.as_bytes()))?;

        Ok(())
    })
    .await??;

    Ok(())
}

fn is_duplicate_error(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<AtomicError<std::io::Error>>()
        .is_some_and(|error| {
            matches!(
                error,
                AtomicError::Io { source, .. }
                    if source.kind() == std::io::ErrorKind::AlreadyExists
            )
        })
}

/// Lists all pending CSRs.
async fn list_pending_csrs() -> Result<Vec<PendingCsr>> {
    let dir = pending_dir();
    if !fs::try_exists(&dir).await? {
        return Ok(Vec::new());
    }

    let mut csrs = Vec::new();
    let mut entries = fs::read_dir(dir).await?;

    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();

        if path.extension().is_some_and(|ext| ext == "pem")
            && let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
        {
            let metadata = fs::metadata(&path).await?;
            let submitted_at = metadata
                .created()
                .or_else(|_| metadata.modified())
                .map_or_default(epoch_seconds_string);

            csrs.push(PendingCsr {
                fingerprint: stem.to_owned(),
                submitted_at,
            });
        }
    }

    Ok(csrs)
}

fn sign_pending_csr(csr_pem: &str) -> Result<(String, String)> {
    let ca_key_pem = std::fs::read_to_string(ca_key_path())
        .map_err(|e| anyhow::anyhow!("CA key not found: {e}"))?;
    let ca_cert_pem = std::fs::read_to_string(ca_cert_path())
        .map_err(|e| anyhow::anyhow!("CA cert not found: {e}"))?;
    let ca_cert = pem::decode_cert(&ca_cert_pem)?;

    let (cert, fingerprint) = csr::sign(csr_pem, &ca_key_pem, &ca_cert)?;
    let cert_pem = pem::encode_cert(&cert)?;

    Ok((cert_pem, fingerprint))
}

/// Checks if a fingerprint is already authorized.
fn is_user_authorized(fingerprint: &str) -> Result<bool> {
    let auth = match config::auth::try_current() {
        Ok(auth) => auth,
        Err(error) => {
            return Err(anyhow::anyhow!("Failed to reload auth config: {error}"));
        }
    };

    Ok(auth.is_some_and(|auth| {
        auth.users
            .iter()
            .any(|user| user.fingerprint == fingerprint)
    }))
}

/// Returns the path for a staging certificate.
fn staging_cert_path(fingerprint: &str) -> PathBuf {
    staging_dir().join(format!("{fingerprint}.crt"))
}

/// Stores a certificate in staging for client pickup.
async fn store_staging_cert(fingerprint: &str, cert_pem: &str) -> Result<()> {
    let dir = staging_dir();
    let path = staging_cert_path(fingerprint);
    let cert = cert_pem.to_owned();

    tokio::task::spawn_blocking(move || -> Result<()> {
        std::fs::create_dir_all(&dir)?;
        AtomicFile::new(&path, AllowOverwrite).write(|file| file.write_all(cert.as_bytes()))?;

        Ok(())
    })
    .await??;

    Ok(())
}

/// Loads a staging certificate and CA cert for a fingerprint.
fn load_staging_cert(fingerprint: &str) -> Result<(String, String)> {
    let ca_pem = std::fs::read_to_string(ca_cert_path())?;
    let cert_pem = std::fs::read_to_string(staging_cert_path(fingerprint))?;
    Ok((ca_pem, cert_pem))
}

/// Adds a user to the auth config and writes it to disk.
fn add_user_to_auth(
    fingerprint: &str,
    permissions: Vec<config::permission::Permission>,
) -> Result<()> {
    let mut auth = match config::auth::try_current() {
        Ok(Some(auth)) => (*auth).clone(),
        Ok(None) => config::auth::State::default(),
        Err(error) => {
            return Err(anyhow::anyhow!("Failed to reload auth config: {error}"));
        }
    };

    auth.users.push(config::auth::User {
        fingerprint: fingerprint.to_owned(),
        permissions,
    });

    let auth_str = config::auth::serialize(&auth)?;
    AtomicFile::new(Path::new(config::auth::AUTH_PATH), AllowOverwrite)
        .write(|file| file.write_all(auth_str.as_bytes()))?;

    Ok(())
}

/// Revokes a user by adding their fingerprint to the revoked list.
fn revoke_user(fingerprint: &str) -> Result<()> {
    let mut auth = match config::auth::try_current() {
        Ok(Some(auth)) => config::auth::State::clone(&auth),
        Ok(None) => config::auth::State::default(),
        Err(error) => {
            return Err(anyhow::anyhow!("Failed to reload auth config: {error}"));
        }
    };

    auth.users.retain(|user| user.fingerprint != fingerprint);

    if !auth.revoked.contains(&fingerprint.to_owned()) {
        auth.revoked.push(fingerprint.to_owned());
    }

    let auth_str = config::auth::serialize(&auth)?;
    AtomicFile::new(Path::new(config::auth::AUTH_PATH), AllowOverwrite)
        .write(|file| file.write_all(auth_str.as_bytes()))?;

    Ok(())
}
