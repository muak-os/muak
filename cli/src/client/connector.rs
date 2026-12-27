//! Thin TLS connector orchestration around shared TLS/TOFU policy.

use core::time::Duration;

use anyhow::{Context as _, Result};
use api::error::ApiError;
use api_http::client::Client;
use config::user::ServerContext;
use tls_client::client::{Connector, Stream};
use tls_client::tofu::State;

/// Timeout applied to TLS connection and HTTP/2 handshake operations.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

const MUAK_SERVER_NAME: &str = "muak-server";
const ALPN_H2: &[u8] = b"h2";
const ALPN: &[&[u8]] = &[ALPN_H2];

/// Connects using a server context with mTLS and performs an HTTP/2 handshake.
///
/// # Errors
///
/// Returns an error when credentials are missing, TLS configuration fails, or
/// the connection or HTTP/2 handshake fails.
pub async fn connect(ctx: &ServerContext) -> Result<Client> {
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
pub async fn connect_tls_insecure(server: &str) -> Result<(Client, String)> {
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

/// Connects via TLS with certificate pinning and performs an HTTP/2 handshake.
///
/// # Errors
///
/// Returns an error when the TLS connection, certificate pin check, or HTTP/2
/// handshake fails.
pub async fn connect_tls_pinned(server: &str, expected_fingerprint: &str) -> Result<Client> {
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
