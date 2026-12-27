//! TLS client connector supporting mTLS, TOFU, and certificate pinning.

extern crate alloc;

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::error::Error;
use core::net::SocketAddr;

use anyhow::{Context as _, Result};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, IpAddr as RustlsIpAddr, PrivateKeyDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::tofu::{State, Verifier};

/// Established client TLS stream.
pub type Stream = TlsStream<TcpStream>;

/// Client TLS connector for mTLS or TOFU/pinning.
#[derive(Clone)]
pub struct Connector {
    inner: TlsConnector,
    server_name: ServerName<'static>,
    server: String,
    alpn_protocols: Vec<Vec<u8>>,
}

impl Connector {
    /// Creates a connector using client credentials for mTLS.
    ///
    /// # Errors
    ///
    /// Returns an error when the CA, certificate, key, ALPN protocol, or server
    /// name is invalid.
    pub fn mtls(
        server: &str,
        server_name: &str,
        ca_pem: &[u8],
        cert_pem: &[u8],
        key_pem: &[u8],
        alpn_protocols: &[&[u8]],
    ) -> Result<Self> {
        let roots = load_roots(ca_pem)?;
        let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(cert_pem)
            .collect::<Result<Vec<_>, _>>()
            .context("Failed to parse client certificate")?;
        let key = PrivateKeyDer::from_pem_slice(key_pem)
            .context("Failed to read/parse client private key")?;

        let mut config = ClientConfig::builder_with_provider(crate::crypto_provider())
            .with_safe_default_protocol_versions()
            .context("Failed to select TLS protocol versions")?
            .with_root_certificates(roots)
            .with_client_auth_cert(certs, key)
            .context("Failed to build client auth config")?;
        let protocols = encode_alpn(alpn_protocols);
        config.alpn_protocols.clone_from(&protocols);

        let server_name = ServerName::try_from(server_name.to_owned())
            .with_context(|| format!("Invalid server name: {server_name}"))?;

        Ok(Self::from_config(config, server, server_name, protocols))
    }

    /// Creates a connector that captures the server fingerprint, optionally pinned.
    ///
    /// # Errors
    ///
    /// Returns an error when the server address is invalid or config creation fails.
    pub fn tofu(
        server: &str,
        state: State,
        pinned_fingerprint: Option<&str>,
        alpn_protocols: &[&[u8]],
    ) -> Result<Self> {
        let server_addr: SocketAddr = server
            .parse()
            .with_context(|| format!("Invalid server address: {server}"))?;
        let verifier = Verifier::new(state, pinned_fingerprint);

        let mut config = ClientConfig::builder_with_provider(crate::crypto_provider())
            .with_safe_default_protocol_versions()
            .context("Failed to select TLS protocol versions")?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        let protocols = encode_alpn(alpn_protocols);
        config.alpn_protocols.clone_from(&protocols);

        let server_name = ServerName::IpAddress(RustlsIpAddr::from(server_addr.ip()));

        Ok(Self::from_config(config, server, server_name, protocols))
    }

    /// Connects to the configured server and completes the TLS handshake.
    ///
    /// # Errors
    ///
    /// Returns an error when the TCP connection or TLS handshake fails, or when
    /// a requested ALPN protocol is not negotiated.
    pub async fn connect(&self) -> Result<Stream> {
        let tcp_stream = TcpStream::connect(&self.server)
            .await
            .with_context(|| format!("Failed to connect to {}", self.server))?;

        let stream = self
            .inner
            .connect(self.server_name.clone(), tcp_stream)
            .await
            .with_context(|| format!("TLS handshake failed with {}", self.server))?;

        let negotiated = stream.get_ref().1.alpn_protocol();
        validate_alpn(&self.server, &self.alpn_protocols, negotiated)?;

        Ok(stream)
    }

    fn from_config(
        config: ClientConfig,
        server: &str,
        server_name: ServerName<'static>,
        alpn_protocols: Vec<Vec<u8>>,
    ) -> Self {
        Self {
            inner: TlsConnector::from(Arc::new(config)),
            server_name,
            server: server.to_owned(),
            alpn_protocols,
        }
    }
}

/// Checks if an error or any of its causes indicates a TLS failure.
///
/// Returns `false` for network and transport failures such as connection
/// refusal.
#[must_use = "callers must branch on the error kind"]
pub fn is_tls_error(error: &(dyn Error + 'static)) -> bool {
    crate::is_tls_error(error)
}

fn validate_alpn(server: &str, requested: &[Vec<u8>], negotiated: Option<&[u8]>) -> Result<()> {
    if requested.is_empty() {
        return Ok(());
    }
    let matched = negotiated.is_some_and(|protocol| {
        requested
            .iter()
            .any(|candidate| candidate.as_slice() == protocol)
    });
    if matched {
        return Ok(());
    }

    anyhow::bail!(
        "TLS handshake with {} did not negotiate ALPN {} (got {:?})",
        server,
        requested_alpn(requested),
        negotiated
    )
}

fn encode_alpn(protocols: &[&[u8]]) -> Vec<Vec<u8>> {
    protocols
        .iter()
        .map(|protocol| (*protocol).to_vec())
        .collect()
}

fn requested_alpn(protocols: &[Vec<u8>]) -> String {
    let mut joined = String::new();
    for (index, protocol) in protocols.iter().enumerate() {
        if index > 0 {
            joined.push_str(", ");
        }
        joined.push_str(&String::from_utf8_lossy(protocol));
    }

    joined
}

fn load_roots(ca_pem: &[u8]) -> Result<RootCertStore> {
    let ca_certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(ca_pem)
        .collect::<Result<Vec<_>, _>>()
        .context("Failed to parse CA certificate")?;

    let mut roots = RootCertStore::empty();
    for cert in ca_certs {
        roots
            .add(cert)
            .context("Failed to add CA cert to root store")?;
    }

    Ok(roots)
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;

#[cfg(test)]
mod tests {
    use anyhow::Result;
    use tls_server::server::Acceptor;
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    use super::common::{self, Material};
    use super::{Connector, Stream};
    use crate::tofu::State;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];

    fn acceptor_without_alpn(material: &Material) -> Acceptor {
        let ca = common::write_pem(&material.ca_pem);
        let cert = common::write_pem(&material.server_cert_pem);
        let key = common::write_pem(&material.server_key_pem);

        Acceptor::load(
            common::path(&ca),
            common::path(&cert),
            common::path(&key),
            &[],
        )
        .expect("build acceptor without ALPN")
    }

    async fn accept_without_alpn(listener: TcpListener, acceptor: Acceptor) {
        let Ok((stream, _peer)) = listener.accept().await else {
            return;
        };
        let Ok(_tls_stream) = acceptor.accept(stream).await else {
            return;
        };
    }

    async fn spawn_without_alpn(material: &Material) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let acceptor = acceptor_without_alpn(material);
        let server = tokio::spawn(accept_without_alpn(listener, acceptor));

        (addr, server)
    }

    fn assert_alpn_rejected(label: &str, result: Result<Stream>) {
        let error = result.expect_err("server without h2 ALPN must be rejected");
        let message = format!("{error:#}");
        assert!(
            message.contains("did not negotiate ALPN h2"),
            "{label} error should report the ALPN mismatch: {message}"
        );
        assert!(
            crate::is_tls_error(error.as_ref()),
            "{label} ALPN mismatch should classify as a TLS error: {message}"
        );
    }

    #[tokio::test]
    async fn rejects_server_without_requested_alpn() {
        // ARRANGE
        let material = common::material();
        assert_eq!(
            pki::cert::compute_fingerprint_der(&material.client_cert_der),
            material.client_fingerprint,
            "fixture client fingerprint must match client certificate"
        );
        let (tofu_addr, tofu_server) = spawn_without_alpn(&material).await;
        let tofu_connector =
            Connector::tofu(&tofu_addr, State::default(), None, ALPN).expect("TOFU connector");
        let (mtls_addr, mtls_server) = spawn_without_alpn(&material).await;
        let mtls_connector = Connector::mtls(
            &mtls_addr,
            "test-server",
            material.ca_pem.as_bytes(),
            material.client_cert_pem.as_bytes(),
            material.client_key_pem.as_bytes(),
            ALPN,
        )
        .expect("mTLS connector");

        // ACT
        let tofu_result = tofu_connector.connect().await;
        let mtls_result = mtls_connector.connect().await;

        // ASSERT
        assert_alpn_rejected("TOFU", tofu_result);
        assert_alpn_rejected("mTLS", mtls_result);
        tofu_server.abort();
        mtls_server.abort();
    }
}
