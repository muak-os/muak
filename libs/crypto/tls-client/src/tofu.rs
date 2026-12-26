//! Trust On First Use certificate verification and fingerprint pinning.

extern crate alloc;

use alloc::string::String;
use alloc::sync::Arc;
use std::sync::OnceLock;

use pki::cert;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error as RustlsError, SignatureScheme};

/// Shared state capturing the server certificate fingerprint during TOFU.
#[derive(Clone, Debug, Default)]
pub struct State {
    inner: Arc<OnceLock<String>>,
}

impl State {
    /// Returns the captured server fingerprint, if one has been recorded.
    #[must_use = "callers need the fingerprint captured during the handshake"]
    pub fn fingerprint(&self) -> Option<&str> {
        self.inner.get().map(String::as_str)
    }

    fn record(&self, fingerprint: String) {
        drop(self.inner.set(fingerprint));
    }
}

/// Server certificate verifier implementing TOFU capture and optional pinning.
#[derive(Debug)]
pub struct Verifier {
    state: State,
    pinned_fingerprint: Option<String>,
}

impl Verifier {
    /// Creates a verifier that records the server fingerprint and optionally pins it.
    #[must_use = "dropping the verifier discards the TOFU state"]
    pub fn new(state: State, pinned_fingerprint: Option<&str>) -> Self {
        Self {
            state,
            pinned_fingerprint: pinned_fingerprint.map(str::to_owned),
        }
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        let fingerprint = cert::compute_fingerprint_der(end_entity.as_ref());

        if let Some(pinned) = self.pinned_fingerprint.as_deref()
            && fingerprint != *pinned
        {
            return Err(RustlsError::General(format!(
                "Server certificate fingerprint mismatch: expected {}, got {}",
                pinned.get(..16).unwrap_or_default(),
                fingerprint.get(..16).unwrap_or_default(),
            )));
        }

        self.state.record(fingerprint);

        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP384_SHA384]
    }
}
