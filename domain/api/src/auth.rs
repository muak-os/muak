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

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{
        ApproveCsrRequest, ApproveCsrResponse, CsrState, PendingCsr, PendingCsrs, SubmitCsrRequest,
        SubmitCsrResponse, User, Users,
    };

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    #[test]
    fn auth_requests_roundtrip_and_reject_unknown_fields() {
        // ARRANGE
        let submit = SubmitCsrRequest {
            csr_pem: "csr".to_owned(),
        };
        let approve = ApproveCsrRequest {
            permissions: vec!["admin".to_owned()],
        };

        // ACT
        let submit_json = serde_json::to_value(&submit).expect("serializes submit request");
        let approve_json = serde_json::to_value(&approve).expect("serializes approve request");
        let unknown_submit = serde_json::from_value::<SubmitCsrRequest>(json!({
            "csr_pem": "csr",
            "extra": true
        }));
        let unknown_approve = serde_json::from_value::<ApproveCsrRequest>(json!({
            "permissions": [],
            "extra": true
        }));
        let missing_submit = serde_json::from_value::<SubmitCsrRequest>(json!({}));
        let missing_approve = serde_json::from_value::<ApproveCsrRequest>(json!({}));

        // ASSERT
        assert_eq!(submit_json, json!({"csr_pem": "csr"}));
        assert_eq!(approve_json, json!({"permissions": ["admin"]}));
        assert!(unknown_submit.is_err(), "unknown submit field rejected");
        assert!(unknown_approve.is_err(), "unknown approve field rejected");
        assert!(missing_submit.is_err(), "missing csr_pem rejected");
        assert!(missing_approve.is_err(), "missing permissions rejected");
        roundtrip(&submit);
        roundtrip(&approve);
    }

    #[test]
    fn auth_responses_roundtrip_and_ignore_unknown_fields() {
        // ARRANGE
        let submit = SubmitCsrResponse {
            fingerprint: "aa:bb".to_owned(),
        };
        let pending_csr = PendingCsr {
            fingerprint: "aa:bb".to_owned(),
            submitted_at: "2026-01-01T00:00:00Z".to_owned(),
        };
        let pending = PendingCsrs {
            csrs: vec![pending_csr],
        };
        let approve = ApproveCsrResponse {
            cert_pem: "cert".to_owned(),
        };
        let user = User {
            fingerprint: "aa:bb".to_owned(),
            permissions: vec!["admin".to_owned(), "vm:read".to_owned()],
        };
        let users = Users {
            users: vec![user],
            revoked_fingerprints: vec!["cc:dd".to_owned()],
        };

        // ACT
        let submit_json = serde_json::to_value(&submit).expect("serializes submit response");
        let pending_json = serde_json::to_value(&pending).expect("serializes pending csrs");
        let users_json = serde_json::to_value(&users).expect("serializes users");
        let with_unknown: Users = serde_json::from_value(json!({
            "users": [{"fingerprint": "x", "permissions": [], "future": 1_i32}],
            "revoked_fingerprints": [],
            "extra": "ignored"
        }))
        .expect("ignores unknown response fields");

        // ASSERT
        assert_eq!(submit_json, json!({"fingerprint": "aa:bb"}));
        assert_eq!(
            pending_json,
            json!({"csrs": [{"fingerprint": "aa:bb", "submitted_at": "2026-01-01T00:00:00Z"}]})
        );
        assert_eq!(
            users_json,
            json!({
                "users": [{"fingerprint": "aa:bb", "permissions": ["admin", "vm:read"]}],
                "revoked_fingerprints": ["cc:dd"]
            })
        );
        assert_eq!(with_unknown.users.len(), 1);
        roundtrip(&submit);
        roundtrip(&pending);
        roundtrip(&approve);
        roundtrip(&users);
    }

    #[test]
    fn csr_state_tagged_json_is_exact() {
        // ARRANGE
        let cases = [
            (CsrState::Pending, json!({"status": "pending"})),
            (
                CsrState::Approved {
                    cert_pem: "cert".to_owned(),
                    ca_pem: "ca".to_owned(),
                    server_name: "server".to_owned(),
                },
                json!({
                    "status": "approved",
                    "cert_pem": "cert",
                    "ca_pem": "ca",
                    "server_name": "server"
                }),
            ),
            (CsrState::Rejected, json!({"status": "rejected"})),
            (CsrState::NotFound, json!({"status": "not_found"})),
        ];

        // ACT
        for (state, expected) in cases {
            let serialized = serde_json::to_value(&state).expect("serializes csr state");
            let decoded: CsrState =
                serde_json::from_value(expected.clone()).expect("deserializes csr state");
            // ASSERT
            assert_eq!(serialized, expected);
            assert_eq!(decoded, state);
        }
    }
}
