//! Certificate enrollment, approval, and user management types.

use serde::{Deserialize, Serialize};

/// Request to submit a certificate signing request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitCsrRequest {
    /// PEM-encoded certificate signing request.
    pub csr_pem: String,
}

/// Response carrying the fingerprint of a submitted request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmitCsrResponse {
    /// Fingerprint assigned to the certificate signing request.
    pub fingerprint: String,
}

/// State of a submitted certificate signing request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CsrState {
    /// Request is awaiting approval.
    Pending,
    /// Request was approved and the certificate is available.
    Approved {
        /// PEM-encoded client certificate.
        cert_pem: String,
        /// PEM-encoded CA certificate.
        ca_pem: String,
        /// Server name covered by the certificate.
        server_name: String,
    },
    /// Request was rejected or revoked.
    Rejected,
    /// No request exists for the fingerprint.
    NotFound,
}

/// Pending certificate signing request summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCsr {
    /// Fingerprint of the pending request.
    pub fingerprint: String,
    /// Submission timestamp text.
    pub submitted_at: String,
}

/// List of pending certificate signing requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCsrs {
    /// Pending requests ordered by submission.
    pub csrs: Vec<PendingCsr>,
}

/// Request to approve a pending certificate signing request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproveCsrRequest {
    /// Permission patterns granted to the approved client.
    pub permissions: Vec<String>,
}

/// Response carrying the issued client certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApproveCsrResponse {
    /// PEM-encoded client certificate.
    pub cert_pem: String,
}

/// Authorized client summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    /// Client certificate fingerprint.
    pub fingerprint: String,
    /// Permissions granted to the client.
    pub permissions: Vec<String>,
}

/// Authorized users and their revoked fingerprints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Users {
    /// Authorized client entries.
    pub users: Vec<User>,
    /// Fingerprints explicitly revoked.
    pub revoked_fingerprints: Vec<String>,
}
