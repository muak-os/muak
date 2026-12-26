//! Tonic connector adapter around shared TLS/TOFU policy.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context as TaskContext, Poll};
use std::io::Error as IoError;

use anyhow::{Context as _, Result};
use api::error::ApiError;
use config::user::ServerContext;
use hyper::Uri;
use hyper_util::rt::TokioIo;
use tls_client::client::{self, Connector, Stream};
use tls_client::tofu;
use tokio::task::JoinHandle;
use tonic::codegen::Service;
use tonic::transport::{Channel, Endpoint};

const MUAK_SERVER_NAME: &str = "muak-server";
const CONNECT_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(5);
const ALPN_H2: &[u8] = b"h2";
const ALPN: &[&[u8]] = &[ALPN_H2];

type ConnectOutput = Result<TokioIo<Stream>, IoError>;

struct ConnectTask {
    handle: JoinHandle<ConnectOutput>,
}

impl Future for ConnectTask {
    type Output = ConnectOutput;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        match Pin::new(&mut self.handle).poll(cx) {
            Poll::Ready(Ok(result)) => Poll::Ready(result),
            Poll::Ready(Err(error)) => Poll::Ready(Err(IoError::other(error))),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Drop for ConnectTask {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

#[derive(Clone)]
struct Tls {
    connector: Connector,
}

impl Service<Uri> for Tls {
    type Response = TokioIo<Stream>;
    type Error = IoError;
    type Future = ConnectTask;

    fn poll_ready(&mut self, _cx: &mut TaskContext<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _uri: Uri) -> Self::Future {
        let connector = self.connector.clone();
        let handle = tokio::spawn(async move {
            connector
                .connect()
                .await
                .map_err(IoError::other)
                .map(TokioIo::new)
        });

        ConnectTask { handle }
    }
}

/// Connects using a server context with mTLS.
pub(crate) async fn connect(ctx: &ServerContext, timeout_secs: u64) -> Result<Channel> {
    let Some((ca, crt, key)) = ctx.credentials().context("Missing client credentials")? else {
        anyhow::bail!("Client credentials are required for this operation");
    };

    let connector = Connector::mtls(&ctx.endpoint, MUAK_SERVER_NAME, &ca, &crt, &key, ALPN)
        .context("Failed to configure TLS")?;

    let endpoint = Endpoint::from_shared(format!("http://{}", ctx.endpoint))
        .context("Invalid endpoint")?
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(core::time::Duration::from_secs(timeout_secs));

    endpoint
        .connect_with_connector(Tls { connector })
        .await
        .map_err(|error| {
            if client::is_tls_error(&error) {
                anyhow::anyhow!(
                    "TLS handshake failed with {}. \
                     If the server is in maintenance mode, use --insecure.",
                    ctx.endpoint,
                )
            } else {
                anyhow::anyhow!("Failed to connect to {}: {}", ctx.endpoint, error)
            }
        })
}

/// Connects via TLS without verifying the server certificate (TOFU model).
pub(crate) async fn connect_tls_insecure(
    server: &str,
    timeout_secs: u64,
) -> Result<(Channel, String)> {
    let state = tofu::State::default();
    let connector = Connector::tofu(server, state.clone(), None, ALPN)?;

    // Use http:// scheme to bypass tonic's TLS check - our connector handles TLS internally
    let endpoint = Endpoint::from_shared(format!("http://{server}"))
        .context("Invalid server address")?
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(core::time::Duration::from_secs(timeout_secs));

    let channel = endpoint
        .connect_with_connector(Tls { connector })
        .await
        .with_context(|| format!("Failed to connect to {server} (TLS)"))?;

    let fingerprint = state
        .fingerprint()
        .context("Server certificate fingerprint not captured during TLS handshake")?
        .to_owned();

    Ok((channel, fingerprint))
}

/// Connects via TLS with certificate pinning: only accepts a server whose
/// certificate fingerprint matches the provided value.
#[cfg(test)]
pub(crate) async fn connect_tls_pinned(
    server: &str,
    timeout_secs: u64,
    expected_fingerprint: &str,
) -> Result<Channel> {
    let connector = Connector::tofu(
        server,
        tofu::State::default(),
        Some(expected_fingerprint),
        ALPN,
    )?;

    let endpoint = Endpoint::from_shared(format!("http://{server}"))
        .context("Invalid server address")?
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(core::time::Duration::from_secs(timeout_secs));

    endpoint
        .connect_with_connector(Tls { connector })
        .await
        .with_context(|| format!("Failed to connect to {server} (TLS pinned)"))
}

/// Connects over mTLS and performs an HTTP/2 handshake for migrated commands.
pub(crate) async fn connect_http(ctx: &ServerContext) -> Result<api_http::Client> {
    let Some((ca, crt, key)) = ctx.credentials().context("Missing client credentials")? else {
        anyhow::bail!("Client credentials are required for this operation");
    };

    let connector = Connector::mtls(&ctx.endpoint, MUAK_SERVER_NAME, &ca, &crt, &key, ALPN)
        .context("Failed to configure TLS")?;
    let stream = connect_stream(&connector, &ctx.endpoint).await?;

    Ok(http2_handshake(stream, &ctx.endpoint).await?)
}

/// Connects over TOFU TLS and returns an HTTP/2 client plus server fingerprint.
pub(crate) async fn connect_http_insecure(server: &str) -> Result<(api_http::Client, String)> {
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

/// Connects over pinned TLS and returns an HTTP/2 client.
///
/// # Errors
///
/// Returns an error when the TLS connection, certificate pin check, or HTTP/2
/// handshake fails.
pub(crate) async fn connect_http_pinned(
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
    use core::convert::Infallible;

    use config::user::ServerContext;
    use hyper::body::Incoming;
    use hyper::server::conn::http2 as server_http2;
    use hyper::{Request, Response, service};
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use muakctl_test_common as common;
    use tls_server::server::{Acceptor, Stream};
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    use super::{
        connect, connect_http, connect_http_insecure, connect_http_pinned,
        connect_tls_insecure, connect_tls_pinned,
    };
    use crate::client::vm_service::ListVmsRequest;
    use crate::client::vm_service::vm_service_client::VmServiceClient;

    async fn serve_stream(stream: Stream) {
        let service = service::service_fn(|_req: Request<Incoming>| async {
            Ok::<_, Infallible>(
                Response::builder()
                    .status(200)
                    .header("content-type", "application/grpc")
                    .header("grpc-status", "12")
                    .header("grpc-message", "Unimplemented")
                    .body(tonic::body::Body::empty())
                    .expect("build gRPC response"),
            )
        });
        let io = TokioIo::new(stream);
        let _serve = server_http2::Builder::new(TokioExecutor::new())
            .serve_connection(io, service)
            .await;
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

    #[tokio::test]
    async fn http_mtls_connector_returns_ready_client() {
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
        let client = connect_http(&ctx).await.expect("mTLS HTTP/2 connect");
        let fingerprint = server.await.expect("server task");

        // ASSERT
        assert!(client.is_ready());
        assert_eq!(
            fingerprint.as_deref(),
            Some(material.client_fingerprint.as_str())
        );
    }

    #[tokio::test]
    async fn http_tofu_connector_returns_fingerprint_and_enforces_pin() {
        // ARRANGE
        let material = common::material().expect("generate TLS material");
        let (acceptor, _ca, _cert, _key) =
            common::loaded_acceptor(&material).expect("load TLS acceptor");
        let (addr, server) = spawn_server(acceptor).await;
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";

        // ACT
        let (client, fingerprint) = connect_http_insecure(&addr)
            .await
            .expect("TOFU HTTP/2 connect");
        let pinned = connect_http_pinned(&addr, &fingerprint).await;
        let mismatch = connect_http_pinned(&addr, wrong).await;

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
    async fn mtls_connector_exposes_channel_and_server_sees_fingerprint() {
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
        let result = connect(&ctx, 5).await;

        // ASSERT
        let channel = result.expect("mTLS connect should succeed");
        let fingerprint = server.await.expect("server task");
        assert_eq!(
            fingerprint.as_deref(),
            Some(material.client_fingerprint.as_str())
        );
        let mut client = VmServiceClient::new(channel);
        let status = client
            .list_vms(tonic::Request::new(ListVmsRequest {}))
            .await
            .expect_err("mock server returns unimplemented");
        assert_eq!(status.code(), tonic::Code::Unimplemented);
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
        let (channel, fingerprint) = connect_tls_insecure(&addr, 5)
            .await
            .expect("TOFU connect should succeed");
        let pinned = connect_tls_pinned(&addr, 5, &fingerprint).await;
        drop(channel);
        let mismatch_result = connect_tls_pinned(&addr, 5, wrong).await;

        // ASSERT
        assert_eq!(fingerprint.len(), 64);
        assert!(
            fingerprint
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()),
            "fingerprint should be lowercase hex: {fingerprint}"
        );
        assert!(
            pinned.is_ok(),
            "matching pin should connect: {:?}",
            pinned.err()
        );
        let mismatch = mismatch_result.expect_err("mismatched pin must fail");
        assert!(
            format!("{mismatch:#}").contains("(TLS pinned)"),
            "pin error should keep its context: {mismatch:#}"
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
        let result = connect(&ctx, 5).await;

        // ASSERT
        let error = result.expect_err("untrusted server certificate must fail");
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
        let result = connect(&ctx, 5).await;

        // ASSERT
        let error = result.expect_err("closed port must fail");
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
