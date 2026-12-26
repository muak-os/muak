//! TLS server acceptor and accepted stream types.

extern crate alloc;

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::pin::Pin;
use core::task::{Context as TaskContext, Poll};
use std::io;

use anyhow::{Context as _, Result};
use pki::cert;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use x509_cert::der::Encode as _;

/// TLS acceptor for server connections.
#[derive(Clone)]
pub struct Acceptor {
    inner: TlsAcceptor,
}

impl Acceptor {
    /// Loads TLS config from CA, server certificate, and server key paths.
    ///
    /// # Errors
    ///
    /// Returns an error if the certificate, key, or CA files cannot be read
    /// or the config cannot be built.
    pub fn load(ca_cert_path: &str, server_cert_path: &str, server_key_path: &str) -> Result<Self> {
        let ca_certs: Vec<CertificateDer<'_>> = CertificateDer::pem_file_iter(ca_cert_path)
            .context("Failed to read CA certificate")?
            .collect::<Result<Vec<_>, _>>()
            .context("Failed to parse CA certificate")?;

        let mut root_store = RootCertStore::empty();
        for cert_der in ca_certs {
            root_store
                .add(cert_der)
                .context("Failed to add CA cert to root store")?;
        }

        let provider = crate::crypto_provider();
        let client_verifier = WebPkiClientVerifier::builder_with_provider(
            Arc::new(root_store),
            Arc::clone(&provider),
        )
        .allow_unauthenticated()
        .build()
        .context("Failed to build client verifier")?;

        let server_certs: Vec<CertificateDer<'_>> = CertificateDer::pem_file_iter(server_cert_path)
            .context("Failed to read server certificate")?
            .collect::<Result<Vec<_>, _>>()
            .context("Failed to parse server certificate")?;

        let server_key = PrivateKeyDer::from_pem_file(server_key_path)
            .context("Failed to read/parse server private key")?;

        let mut server_config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .context("Failed to select TLS protocol versions")?
            .with_client_cert_verifier(client_verifier)
            .with_single_cert(server_certs, server_key)
            .context("Failed to build server config")?;

        server_config.alpn_protocols = vec![crate::ALPN_H2.to_vec()];

        Ok(Self {
            inner: TlsAcceptor::from(Arc::new(server_config)),
        })
    }

    /// Generates ephemeral maintenance CA and server config in memory.
    ///
    /// # Errors
    ///
    /// Returns an error if the ephemeral CA or server certificate cannot be
    /// generated or encoded.
    pub fn ephemeral() -> Result<Self> {
        let (ca_signer, ca_cert) =
            cert::generate_ca("Muak Ephemeral CA", "Muak").context("Failed to generate CA")?;

        let (server_signer, server_cert) =
            cert::generate_server("muak-server", "Muak", &ca_signer, &ca_cert)
                .context("Failed to generate server certificate")?;

        let ca_cert_der = ca_cert
            .to_der()
            .context("Failed to encode CA certificate")?;
        let server_cert_der = server_cert
            .to_der()
            .context("Failed to encode server certificate")?;
        let server_key_der = server_signer.pkcs8_der().to_vec();

        let mut root_store = RootCertStore::empty();
        root_store
            .add(CertificateDer::from(ca_cert_der))
            .context("Failed to add CA cert to root store")?;

        let provider = crate::crypto_provider();
        let client_verifier = WebPkiClientVerifier::builder_with_provider(
            Arc::new(root_store),
            Arc::clone(&provider),
        )
        .allow_unauthenticated()
        .build()
        .context("Failed to build client verifier")?;

        let server_certs = vec![CertificateDer::from(server_cert_der)];
        let server_key = PrivateKeyDer::try_from(server_key_der)
            .map_err(|e| anyhow::anyhow!("Failed to parse server key: {e}"))?;

        let mut server_config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .context("Failed to select TLS protocol versions")?
            .with_client_cert_verifier(client_verifier)
            .with_single_cert(server_certs, server_key)
            .context("Failed to build server config")?;

        server_config.alpn_protocols = vec![crate::ALPN_H2.to_vec()];

        Ok(Self {
            inner: TlsAcceptor::from(Arc::new(server_config)),
        })
    }

    /// Accepts a TLS connection on an accepted TCP stream.
    ///
    /// # Errors
    ///
    /// Returns an error when the TLS handshake fails.
    pub async fn accept(&self, stream: TcpStream) -> Result<Stream> {
        let inner = self.inner.accept(stream).await?;

        Ok(Stream::new(inner))
    }
}

/// Accepted server TLS stream with client certificate details.
pub struct Stream {
    inner: TlsStream<TcpStream>,
    certificate: Option<CertificateDer<'static>>,
    fingerprint: Option<String>,
}

impl Stream {
    /// Returns the accepted client certificate DER bytes, if authenticated.
    #[must_use = "callers must branch on whether a client certificate was presented"]
    pub fn client_certificate(&self) -> Option<&[u8]> {
        self.certificate.as_ref().map(CertificateDer::as_ref)
    }

    /// Returns the lowercase hex SHA-256 fingerprint of the client certificate.
    #[must_use = "callers must branch on whether a client certificate was presented"]
    pub fn client_fingerprint(&self) -> Option<&str> {
        self.fingerprint.as_deref()
    }

    fn new(inner: TlsStream<TcpStream>) -> Self {
        let certificate = inner
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|certs| certs.first().cloned());
        let fingerprint = certificate
            .as_ref()
            .map(|cert| cert::compute_fingerprint_der(cert.as_ref()));

        Self {
            inner,
            certificate,
            fingerprint,
        }
    }
}

impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Checks if an error or any of its causes indicates a TLS failure.
///
/// Returns `false` for network and transport failures such as connection
/// refusal.
#[must_use = "callers must branch on the error kind"]
pub fn is_tls_error(error: &(dyn core::error::Error + 'static)) -> bool {
    crate::is_tls_error(error)
}
