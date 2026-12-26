//! Thin TLS connector orchestration around shared TLS/TOFU policy.

use core::time::Duration;

use anyhow::{Context as _, Result};
use api::error::ApiError;
use config::user::ServerContext;
use tls_client::client::{self, Connector, Stream};
use tls_client::tofu;

const MUAK_SERVER_NAME: &str = "muak-server";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const ALPN_H2: &[u8] = b"h2";
const ALPN: &[&[u8]] = &[ALPN_H2];

/// Connects using a server context with mTLS and performs an HTTP/2 handshake.
///
/// # Errors
///
/// Returns an error when credentials are missing, TLS configuration fails, or
/// the connection or HTTP/2 handshake fails.
pub(crate) async fn connect(ctx: &ServerContext) -> Result<api_http::Client> {
    let Some((ca, crt, key)) = ctx.credentials().context("Missing client credentials")? else {
        anyhow::bail!("Client credentials are required for this operation");
    };

    let connector = Connector::mtls(&ctx.endpoint, MUAK_SERVER_NAME, &ca, &crt, &key, ALPN)
        .context("Failed to configure TLS")?;
    let stream = connect_stream(&connector, &ctx.endpoint).await?;

    Ok(http2_handshake(stream, &ctx.endpoint).await?)
}

/// Connects via TLS without verifying the server certificate (TOFU model) and
/// returns the HTTP/2 client plus the captured server fingerprint.
///
/// # Errors
///
/// Returns an error when TLS configuration or the connection fails, or when
/// the server fingerprint is not captured.
pub(crate) async fn connect_tls_insecure(server: &str) -> Result<(api_http::Client, String)> {
    let state = tofu::State::default();
    let connector = Connector::tofu(server, state.clone(), None, ALPN)?;
    let stream = connect_stream(&connector, server).await?;
    let client = http2_handshake(stream, server).await?;
    let fingerprint = state
        .fingerprint()
        .context("Server certificate fingerprint not captured during TLS handshake")?
        .to_owned();

    Ok((client, fingerprint))
}

/// Connects via TLS with certificate pinning and performs an HTTP/2 handshake.
///
/// # Errors
///
/// Returns an error when the TLS connection, certificate pin check, or HTTP/2
/// handshake fails.
pub(crate) async fn connect_tls_pinned(
    server: &str,
    expected_fingerprint: &str,
) -> Result<api_http::Client> {
    let connector = Connector::tofu(
        server,
        tofu::State::default(),
        Some(expected_fingerprint),
        ALPN,
    )?;
    let stream = connect_stream(&connector, server).await?;

    Ok(http2_handshake(stream, server).await?)
}

async fn connect_stream(connector: &Connector, endpoint: &str) -> Result<Stream, ApiError> {
    match tokio::time::timeout(CONNECT_TIMEOUT, connector.connect()).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(error)) if client::is_tls_error(error.as_ref()) => {
            Err(ApiError::unavailable(format!(
                "TLS handshake failed with {endpoint}. If the server is in maintenance mode, use --insecure."
            )))
        }
        Ok(Err(error)) => Err(ApiError::unavailable(format!(
            "Failed to connect to {endpoint}: {error}"
        ))),
        Err(_elapsed) => Err(ApiError::timeout(format!(
            "Connection to {endpoint} timed out"
        ))),
    }
}

async fn http2_handshake(stream: Stream, endpoint: &str) -> Result<api_http::Client, ApiError> {
    api_http::client::handshake(stream, CONNECT_TIMEOUT)
        .await
        .map_err(|error| {
            ApiError::new(
                error.code(),
                format!(
                    "Failed to perform HTTP/2 handshake with {endpoint}: {}",
                    error.message()
                ),
            )
        })
}

#[cfg(test)]
mod tests {
    use core::future::{Ready, ready};
    use core::time::Duration;

    use api::error::ApiError;
    use api_http::Body;
    use config::user::ServerContext;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common as common;
    use tls_server::server::{Acceptor, Stream};
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    use super::{CONNECT_TIMEOUT, connect, connect_tls_insecure, connect_tls_pinned};

    fn ok_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        ready(api_http::json_response(
            StatusCode::OK,
            &api::version::Info {
                version: "test".to_owned(),
            },
        ))
    }

    async fn serve_stream(stream: Stream) {
        let _served = api_http::server::serve_connection(stream, ok_handler).await;
    }

    async fn serve_connection(acceptor: Acceptor, stream: tokio::net::TcpStream) {
        if let Ok(tls_stream) = acceptor.accept(stream).await {
            serve_stream(tls_stream).await;
        }
    }

    async fn accept_loop(listener: TcpListener, acceptor: Acceptor) {
        while let Ok((stream, _peer)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let _task = tokio::spawn(serve_connection(acceptor, stream));
        }
    }

    async fn spawn_server(acceptor: Acceptor) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let handle = tokio::spawn(accept_loop(listener, acceptor));

        (addr, handle)
    }

    async fn accept_mtls_connection(listener: TcpListener, acceptor: Acceptor) -> Option<String> {
        let Ok((stream, _peer)) = listener.accept().await else {
            return None;
        };
        let Ok(tls_stream) = acceptor.accept(stream).await else {
            return None;
        };
        let fingerprint = tls_stream.client_fingerprint().map(str::to_owned);
        let _serve = tokio::spawn(serve_stream(tls_stream));

        fingerprint
    }

    async fn spawn_mtls_server(acceptor: Acceptor) -> (String, JoinHandle<Option<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind listener");
        let addr = listener.local_addr().expect("local addr").to_string();
        let handle = tokio::spawn(accept_mtls_connection(listener, acceptor));

        (addr, handle)
    }

    #[test]
    fn connect_and_handshake_timeout_is_five_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(5));
    }

    #[tokio::test]
    async fn mtls_connector_uses_h2_alpn_and_muak_server_name() {
        // ARRANGE
        let material = common::material().expect("generate TLS material");
        let (acceptor, _ca, _cert, _key) =
            common::loaded_acceptor(&material).expect("load TLS acceptor");
        let (addr, server) = spawn_mtls_server(acceptor).await;
        let ctx = ServerContext::from_pem(
            &addr,
            &material.ca_pem,
            &material.client_cert_pem,
            material.client_key_pem.as_bytes(),
        );

        // ACT
        let client = connect(&ctx).await.expect("mTLS HTTP/2 connect");
        let fingerprint = server.await.expect("server task");

        // ASSERT
        assert!(client.is_ready());
        assert_eq!(
            fingerprint.as_deref(),
            Some(material.client_fingerprint.as_str())
        );
    }

    #[tokio::test]
    async fn tofu_connector_returns_fingerprint_and_enforces_pin() {
        // ARRANGE
        let material = common::material().expect("generate TLS material");
        let (acceptor, _ca, _cert, _key) =
            common::loaded_acceptor(&material).expect("load TLS acceptor");
        let (addr, server) = spawn_server(acceptor).await;
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";

        // ACT
        let (client, fingerprint) = connect_tls_insecure(&addr)
            .await
            .expect("TOFU HTTP/2 connect");
        let pinned = connect_tls_pinned(&addr, &fingerprint).await;
        let mismatch = connect_tls_pinned(&addr, wrong).await;

        // ASSERT
        assert!(client.is_ready());
        assert_eq!(fingerprint.len(), 64);
        assert!(pinned.is_ok(), "matching pin should connect");
        let error = mismatch.err().expect("mismatched pin must fail");
        assert!(
            format!("{error:#}").contains("TLS handshake failed"),
            "pin mismatch should map to TLS failure: {error:#}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn mtls_connect_classifies_tls_failure() {
        // ARRANGE
        let server_material = common::material().expect("generate TLS material");
        let (acceptor, _ca, _cert, _key) =
            common::loaded_acceptor(&server_material).expect("load TLS acceptor");
        let (addr, server) = spawn_server(acceptor).await;
        let client_material = common::material().expect("generate TLS material");
        let ctx = ServerContext::from_pem(
            &addr,
            &client_material.ca_pem,
            &client_material.client_cert_pem,
            client_material.client_key_pem.as_bytes(),
        );

        // ACT
        let result = connect(&ctx).await;

        // ASSERT
        let error = result
            .err()
            .expect("untrusted server certificate must fail");
        let message = format!("{error:#}");
        assert!(
            message.contains("TLS handshake failed with"),
            "TLS failure should use the TLS message: {message}"
        );
        assert!(
            message.contains("use --insecure"),
            "TLS failure should hint --insecure: {message}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn mtls_connect_classifies_transport_failure() {
        // ARRANGE
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind closed port");
        let addr = listener
            .local_addr()
            .expect("closed local addr")
            .to_string();
        drop(listener);
        let material = common::material().expect("generate TLS material");
        let ctx = ServerContext::from_pem(
            &addr,
            &material.ca_pem,
            &material.client_cert_pem,
            material.client_key_pem.as_bytes(),
        );

        // ACT
        let result = connect(&ctx).await;

        // ASSERT
        let error = result.err().expect("closed port must fail");
        let message = format!("{error:#}");
        assert!(
            message.contains("Failed to connect to"),
            "transport failure should use the connect message: {message}"
        );
        assert!(
            !message.contains("TLS handshake failed"),
            "transport failure must not be classified as TLS: {message}"
        );
    }
}
