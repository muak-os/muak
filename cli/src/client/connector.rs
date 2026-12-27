//! Tonic connector adapter around shared TLS/TOFU policy.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context as TaskContext, Poll};
use core::time::Duration;
use std::io::Error as IoError;

use anyhow::{Context as _, Result};
use api::error::ApiError;
use api_http::client::Client;
use config::user::ServerContext;
use hyper::Uri;
use hyper_util::rt::TokioIo;
use tls_client::client::{Connector, Stream};
use tls_client::tofu::State;
use tokio::task::JoinHandle;
use tonic::codegen::Service;
use tonic::transport::{Channel, Endpoint};

const MUAK_SERVER_NAME: &str = "muak-server";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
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
///
/// # Errors
///
/// Returns an error when credentials are missing, the endpoint is invalid, or
/// the TLS connection cannot be established.
pub async fn connect(ctx: &ServerContext, timeout_secs: u64) -> Result<Channel> {
    let Some((ca, crt, key)) = ctx.credentials().context("Missing client credentials")? else {
        anyhow::bail!("Client credentials are required for this operation");
    };

    let connector = Connector::mtls(&ctx.endpoint, MUAK_SERVER_NAME, &ca, &crt, &key, ALPN)
        .context("Failed to configure TLS")?;

    let endpoint = Endpoint::from_shared(format!("http://{}", ctx.endpoint))
        .context("Invalid endpoint")?
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(Duration::from_secs(timeout_secs));

    endpoint
        .connect_with_connector(Tls { connector })
        .await
        .map_err(|error| {
            if tls_client::client::is_tls_error(&error) {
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
///
/// # Errors
///
/// Returns an error when the server address is invalid, the connection fails,
/// or the server certificate fingerprint cannot be captured.
pub async fn connect_tls_insecure(server: &str, timeout_secs: u64) -> Result<(Channel, String)> {
    let state = State::default();
    let connector = Connector::tofu(server, state.clone(), None, ALPN)?;

    // Use http:// scheme to bypass tonic's TLS check - our connector handles TLS internally
    let endpoint = Endpoint::from_shared(format!("http://{server}"))
        .context("Invalid server address")?
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(Duration::from_secs(timeout_secs));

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
///
/// # Errors
///
/// Returns an error when the server address is invalid, the connection fails,
/// or the server certificate fingerprint does not match the expected pin.
pub async fn connect_tls_pinned(
    server: &str,
    timeout_secs: u64,
    expected_fingerprint: &str,
) -> Result<Channel> {
    let connector = Connector::tofu(server, State::default(), Some(expected_fingerprint), ALPN)?;

    let endpoint = Endpoint::from_shared(format!("http://{server}"))
        .context("Invalid server address")?
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(Duration::from_secs(timeout_secs));

    endpoint
        .connect_with_connector(Tls { connector })
        .await
        .with_context(|| format!("Failed to connect to {server} (TLS pinned)"))
}

/// Connects over mTLS and performs an HTTP/2 handshake for migrated commands.
///
/// # Errors
///
/// Returns an error when credentials are missing or the TLS/HTTP/2 connection
/// cannot be established.
pub async fn connect_http(ctx: &ServerContext) -> Result<Client> {
    let Some((ca, crt, key)) = ctx.credentials().context("Missing client credentials")? else {
        anyhow::bail!("Client credentials are required for this operation");
    };

    let connector = Connector::mtls(&ctx.endpoint, MUAK_SERVER_NAME, &ca, &crt, &key, ALPN)
        .context("Failed to configure TLS")?;
    let stream = connect_stream(&connector, &ctx.endpoint).await?;

    Ok(http2_handshake(stream, &ctx.endpoint).await?)
}

/// Connects over TOFU TLS and returns an HTTP/2 client plus server fingerprint.
///
/// # Errors
///
/// Returns an error when the TLS connection fails, the HTTP/2 handshake fails,
/// or the server certificate fingerprint cannot be captured.
pub async fn connect_http_insecure(server: &str) -> Result<(Client, String)> {
    let state = State::default();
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
pub async fn connect_http_pinned(server: &str, expected_fingerprint: &str) -> Result<Client> {
    let connector = Connector::tofu(server, State::default(), Some(expected_fingerprint), ALPN)?;
    let stream = connect_stream(&connector, server).await?;

    Ok(http2_handshake(stream, server).await?)
}

async fn connect_stream(connector: &Connector, endpoint: &str) -> Result<Stream, ApiError> {
    match tokio::time::timeout(CONNECT_TIMEOUT, connector.connect()).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(error)) if tls_client::client::is_tls_error(error.as_ref()) => {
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

async fn http2_handshake(stream: Stream, endpoint: &str) -> Result<Client, ApiError> {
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
