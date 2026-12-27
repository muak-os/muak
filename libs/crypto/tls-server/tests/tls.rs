//! Integration tests for TLS server config loading and error classification.

mod common;

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};

    use anyhow::Error as AnyhowError;
    use rustls::Error as RustlsError;
    use tls_server::server::Acceptor;

    use crate::common;

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];

    #[test]
    fn loads_config_with_valid_paths() {
        // ARRANGE
        let material = common::material();
        let ca = common::write_pem(&material.ca);
        let cert = common::write_pem(&material.cert);
        let key = common::write_pem(&material.key);

        // ACT
        let result = Acceptor::load(
            common::path(&ca),
            common::path(&cert),
            common::path(&key),
            ALPN,
        );

        // ASSERT
        assert!(
            result.is_ok(),
            "valid TLS config should load: {:?}",
            result.err()
        );
    }

    #[test]
    fn load_config_with_missing_ca_fails() {
        // ARRANGE
        let ca_path = "/nonexistent/ca.crt";
        let server_cert_path = "/nonexistent/server.crt";
        let server_key_path = "/nonexistent/server.key";

        // ACT
        let result = Acceptor::load(ca_path, server_cert_path, server_key_path, ALPN);

        // ASSERT
        let Err(error) = result else {
            panic!("missing CA cert should fail");
        };
        assert!(
            error.to_string().contains("CA certificate"),
            "error should mention CA certificate: {error}"
        );
    }

    #[test]
    fn loads_config_from_pem() {
        // ARRANGE
        let material = common::material();

        // ACT
        let result = Acceptor::from_pem(
            material.ca.as_bytes(),
            material.cert.as_bytes(),
            material.key.as_bytes(),
            ALPN,
        );

        // ASSERT
        assert!(
            result.is_ok(),
            "valid PEM config should load: {:?}",
            result.err()
        );
    }

    #[test]
    fn from_pem_with_invalid_ca_fails() {
        // ARRANGE
        let material = common::material();
        let invalid_ca = b"not a PEM certificate";

        // ACT
        let result = Acceptor::from_pem(
            invalid_ca,
            material.cert.as_bytes(),
            material.key.as_bytes(),
            ALPN,
        );

        // ASSERT
        let Err(error) = result else {
            panic!("invalid CA PEM should fail");
        };
        assert!(
            error
                .to_string()
                .contains("Failed to build client verifier"),
            "error should explain the client verifier failure: {error}"
        );
    }

    #[test]
    fn from_pem_with_malformed_ca_pem_fails() {
        // ARRANGE
        let material = common::material();
        let malformed_ca = b"-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----";

        // ACT
        let result = Acceptor::from_pem(
            malformed_ca,
            material.cert.as_bytes(),
            material.key.as_bytes(),
            ALPN,
        );

        // ASSERT
        let Err(error) = result else {
            panic!("malformed CA PEM should fail");
        };
        assert!(
            error.to_string().contains("Failed to parse CA certificate"),
            "error should explain the CA parse failure: {error}"
        );
    }

    #[test]
    fn network_and_tls_errors_are_classified() {
        // ARRANGE
        let transport_error = AnyhowError::new(Error::new(
            ErrorKind::ConnectionRefused,
            "Connection refused",
        ))
        .context("Failed to connect to 127.0.0.1:1");
        let tls_error =
            AnyhowError::new(RustlsError::General("invalid peer certificate".to_owned()))
                .context("TLS handshake failed with 127.0.0.1:1");

        // ACT
        let transport_is_tls = tls_server::server::is_tls_error(transport_error.as_ref());
        let tls_is_tls = tls_server::server::is_tls_error(tls_error.as_ref());

        // ASSERT
        assert!(!transport_is_tls);
        assert!(tls_is_tls);
    }
}
