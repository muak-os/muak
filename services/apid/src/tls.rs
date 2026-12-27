//! Muak TLS policy for persistent and ephemeral maintenance configurations.

use anyhow::{Context as _, Result};
use tls_server::server::Acceptor;

use crate::constants;

const ALPN_H2: &[u8] = b"h2";
const ALPN: &[&[u8]] = &[ALPN_H2];

/// Loads the persistent server acceptor from configured certificate paths.
///
/// # Errors
///
/// Returns an error if the persistent certificates cannot be read or parsed.
pub(crate) fn load_acceptor() -> Result<Acceptor> {
    Acceptor::load(
        constants::CA_CERT_PATH,
        constants::SERVER_CERT_PATH,
        constants::SERVER_KEY_PATH,
        ALPN,
    )
}

/// Generates an ephemeral maintenance CA and server acceptor in memory.
///
/// # Errors
///
/// Returns an error if the ephemeral CA or server certificate cannot be
/// generated or encoded.
pub(crate) fn ephemeral_acceptor() -> Result<Acceptor> {
    let (ca_signer, ca_cert) =
        pki::cert::generate_ca("Muak Ephemeral CA", "Muak").context("Failed to generate CA")?;

    let (server_signer, server_cert) =
        pki::cert::generate_server("muak-server", "Muak", &ca_signer, &ca_cert)
            .context("Failed to generate server certificate")?;

    let ca_pem = pki::pem::encode_cert(&ca_cert).context("Failed to encode CA certificate")?;
    let server_cert_pem =
        pki::pem::encode_cert(&server_cert).context("Failed to encode server certificate")?;
    let server_key_pem = pki::pem::encode_pkcs8(server_signer.pkcs8_der())
        .context("Failed to encode server private key")?;

    Acceptor::from_pem(
        ca_pem.as_bytes(),
        server_cert_pem.as_bytes(),
        server_key_pem.as_bytes(),
        ALPN,
    )
}
