//! Integration tests for TLS client behavior and TLS error classification.

mod common;

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};
    use std::net::TcpListener as StdTcpListener;

    use anyhow::{Context as _, Error as AnyhowError, Result};
    use rustls::Error as RustlsError;
    use rustls::client::danger::ServerCertVerifier as _;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use tempfile::NamedTempFile;
    use tls_client::client::{Connector, Stream as ClientStream};
    use tls_client::tofu::{State, Verifier};
    use tls_server::server::{Acceptor, Stream as ServerStream};
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;
    use x509_cert::der::Encode as _;

    use crate::common::{self, Material};

    const ALPN_H2: &[u8] = b"h2";
    const ALPN: &[&[u8]] = &[ALPN_H2];

    async fn bind() -> (TcpListener, String) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();

        (listener, addr)
    }

    async fn handshake(
        connector: &Connector,
        listener: &TcpListener,
        acceptor: &Acceptor,
    ) -> (Result<ClientStream>, Result<ServerStream>) {
        let client = connector.connect();
        let server = async {
            let (stream, _peer) = listener.accept().await.context("accept TCP")?;

            acceptor.accept(stream).await
        };

        tokio::join!(client, server)
    }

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

    fn assert_alpn_rejected(label: &str, result: Result<ClientStream>) {
        let error = result.expect_err("server without h2 ALPN must be rejected");
        let message = format!("{error:#}");
        assert!(
            message.contains("did not negotiate ALPN h2"),
            "{label} error should report the ALPN mismatch: {message}"
        );
        assert!(
            tls_client::client::is_tls_error(error.as_ref()),
            "{label} ALPN mismatch should classify as a TLS error: {message}"
        );
    }

    fn loaded_acceptor(
        material: &Material,
    ) -> (Acceptor, NamedTempFile, NamedTempFile, NamedTempFile) {
        let ca = common::write_pem(&material.ca_pem);
        let cert = common::write_pem(&material.server_cert_pem);
        let key = common::write_pem(&material.server_key_pem);
        let acceptor = Acceptor::load(
            common::path(&ca),
            common::path(&cert),
            common::path(&key),
            ALPN,
        )
        .expect("load TLS config");

        (acceptor, ca, cert, key)
    }

    #[test]
    fn verifier_captures_fingerprint_and_enforces_pin() {
        // ARRANGE
        let material = common::material();
        let ca_cert = pki::pem::decode_cert(&material.ca_pem).expect("decode CA cert");
        let ca_cert_der = ca_cert.to_der().expect("encode CA cert DER");
        let cert_der = CertificateDer::from(ca_cert_der.clone());
        let server_name = ServerName::try_from("test-server").expect("server name");
        let expected = pki::cert::compute_fingerprint_der(&ca_cert_der);
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";
        let mismatch_state = State::default();
        let mismatch = Verifier::new(mismatch_state.clone(), Some(wrong));

        // ACT
        let mismatch_result =
            mismatch.verify_server_cert(&cert_der, &[], &server_name, &[], UnixTime::now());
        let capture_state = State::default();
        let capture = Verifier::new(capture_state.clone(), None);
        let capture_result =
            capture.verify_server_cert(&cert_der, &[], &server_name, &[], UnixTime::now());
        let pinned_state = State::default();
        let pinned = Verifier::new(pinned_state.clone(), Some(&expected));
        let pinned_result =
            pinned.verify_server_cert(&cert_der, &[], &server_name, &[], UnixTime::now());

        // ASSERT
        assert!(mismatch_result.is_err(), "pinned mismatch must fail");
        assert!(
            mismatch_state.fingerprint().is_none(),
            "mismatch must not capture"
        );
        assert!(capture_result.is_ok(), "TOFU capture should succeed");
        assert_eq!(capture_state.fingerprint(), Some(expected.as_str()));
        assert!(pinned_result.is_ok(), "matching pin should succeed");
        assert_eq!(pinned_state.fingerprint(), Some(expected.as_str()));
    }

    #[tokio::test]
    async fn tofu_handshake_captures_fingerprint_and_respects_pin() {
        // ARRANGE
        let material = common::material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (listener, addr) = bind().await;
        let state = State::default();
        let connector = Connector::tofu(&addr, state.clone(), None, ALPN).expect("TOFU connector");

        // ACT
        let (client_result, server_result) = handshake(&connector, &listener, &acceptor).await;
        let fingerprint = state.fingerprint().map(str::to_owned);
        let pinned_connector =
            Connector::tofu(&addr, State::default(), fingerprint.as_deref(), ALPN)
                .expect("pinned connector");
        let (pinned_client, pinned_server) =
            handshake(&pinned_connector, &listener, &acceptor).await;
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";
        let mismatch_connector = Connector::tofu(&addr, State::default(), Some(wrong), ALPN)
            .expect("mismatch connector");
        let (mismatch_client, _mismatch_server) =
            handshake(&mismatch_connector, &listener, &acceptor).await;

        // ASSERT
        let client_stream = client_result.expect("TOFU client handshake");
        let server_stream = server_result.expect("TOFU server handshake");
        assert_eq!(client_stream.get_ref().1.alpn_protocol(), Some(ALPN_H2));
        assert!(server_stream.client_fingerprint().is_none());
        let fingerprint = fingerprint.expect("fingerprint captured");
        assert_eq!(fingerprint.len(), 64);
        assert!(
            pinned_client.is_ok(),
            "matching pin should connect: {:?}",
            pinned_client.err()
        );
        assert!(
            pinned_server.is_ok(),
            "matching pin server failed: {:?}",
            pinned_server.err()
        );
        let mismatch_error = mismatch_client.expect_err("mismatched pin must fail");
        assert!(
            tls_client::client::is_tls_error(mismatch_error.as_ref()),
            "pin mismatch should classify as TLS error: {mismatch_error:#}"
        );
    }

    #[tokio::test]
    async fn mtls_handshake_exposes_client_certificate_and_alpn() {
        // ARRANGE
        let material = common::material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (listener, addr) = bind().await;
        let connector = Connector::mtls(
            &addr,
            "test-server",
            material.ca_pem.as_bytes(),
            material.client_cert_pem.as_bytes(),
            material.client_key_pem.as_bytes(),
            ALPN,
        )
        .expect("mTLS connector");

        // ACT
        let (client_result, server_result) = handshake(&connector, &listener, &acceptor).await;

        // ASSERT
        let client_stream = client_result.expect("mTLS client handshake");
        let server_stream = server_result.expect("mTLS server handshake");
        assert_eq!(client_stream.get_ref().1.alpn_protocol(), Some(ALPN_H2));
        assert_eq!(
            server_stream.client_fingerprint(),
            Some(material.client_fingerprint.as_str())
        );
        assert_eq!(
            server_stream.client_certificate(),
            Some(material.client_cert_der.as_slice())
        );
    }

    #[tokio::test]
    async fn loaded_acceptor_allows_unauthenticated_client() {
        // ARRANGE
        let material = common::material();
        let (acceptor, _ca, _cert, _key) = loaded_acceptor(&material);
        let (listener, addr) = bind().await;
        let connector =
            Connector::tofu(&addr, State::default(), None, ALPN).expect("TOFU connector");

        // ACT
        let (client_result, server_result) = handshake(&connector, &listener, &acceptor).await;

        // ASSERT
        let client_stream = client_result.expect("unauthenticated client handshake");
        let server_stream = server_result.expect("server allows unauthenticated client");
        assert_eq!(client_stream.get_ref().1.alpn_protocol(), Some(ALPN_H2));
        assert!(server_stream.client_fingerprint().is_none());
        assert!(server_stream.client_certificate().is_none());
    }

    #[tokio::test]
    async fn network_and_tls_errors_are_classified() {
        // ARRANGE
        let transport_error = AnyhowError::new(Error::new(
            ErrorKind::ConnectionRefused,
            "Connection refused",
        ))
        .context("Failed to connect to 127.0.0.1:1");
        let tls_error =
            AnyhowError::new(RustlsError::General("invalid peer certificate".to_owned()))
                .context("TLS handshake failed with 127.0.0.1:1");
        let closed_listener = StdTcpListener::bind("127.0.0.1:0").expect("bind closed port");
        let closed_addr = closed_listener.local_addr().expect("closed local addr");
        drop(closed_listener);
        let connector = Connector::tofu(&closed_addr.to_string(), State::default(), None, ALPN)
            .expect("connector");

        // ACT
        let actual_transport_error = connector
            .connect()
            .await
            .expect_err("closed port must fail");

        // ASSERT
        assert!(!tls_client::client::is_tls_error(transport_error.as_ref()));
        assert!(tls_client::client::is_tls_error(tls_error.as_ref()));
        assert!(!tls_server::server::is_tls_error(transport_error.as_ref()));
        assert!(tls_server::server::is_tls_error(tls_error.as_ref()));
        assert!(
            !tls_client::client::is_tls_error(actual_transport_error.as_ref()),
            "connection refused should be a transport error: {actual_transport_error:#}"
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
