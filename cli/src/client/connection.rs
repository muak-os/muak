//! Connection resolution and version preflight for HTTP commands.

use core::time::Duration;

use anyhow::{Error as AnyhowError, Result};
use api::error::{ApiError, Code};
use api::route::Method;
use api::version::Info;
use api_http::client::Client;
use config::user::{ClientConfig, ServerContext};
use tui::console::Console;

use super::connector;
use crate::Cli;
use crate::commands::version;

// Fixed budget for version preflight so follow streams do not wait on
// command-level timeouts.
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(30);

/// A reconnectable HTTP/2 client source for long-running commands.
#[derive(Clone)]
pub enum Session {
    /// Reuses a fixed client, used by tests and single-connection commands.
    Client(Client),
    /// Reconnects over mTLS from a server context.
    Context(ServerContext),
    /// Reconnects over pinned TLS during enrollment.
    Pinned {
        endpoint: String,
        server_fingerprint: String,
    },
}

impl Session {
    /// Returns a client ready for one request, reconnecting for contexts.
    ///
    /// # Errors
    ///
    /// Returns an error when the TLS connection or HTTP/2 handshake fails.
    pub(crate) async fn connect(&self) -> Result<Client> {
        match *self {
            Self::Client(ref client) => Ok(client.clone()),
            Self::Context(ref ctx) => connector::connect(ctx).await,
            Self::Pinned {
                ref endpoint,
                ref server_fingerprint,
            } => connector::connect_tls_pinned(endpoint, server_fingerprint).await,
        }
    }
}

/// Returns true when the error chain carries a retryable transport API error.
#[must_use = "the retry decision must be checked"]
pub fn is_transport_error(error: &AnyhowError) -> bool {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ApiError>())
        .is_some_and(|error| matches!(error.code(), Code::Unavailable | Code::Timeout))
}

/// Resolves an HTTP/2 JSON client connection for CLI commands.
///
/// # Errors
///
/// Returns an error when the endpoint/context is missing or the TLS/HTTP2
/// connection fails.
pub(crate) async fn resolve_http(
    cli: &Cli,
    skip_preflight: bool,
    console: &Console,
) -> Result<(Client, String, Option<String>)> {
    if cli.insecure {
        let endpoint = cli.endpoint.as_ref().ok_or_else(|| {
            anyhow::anyhow!("--insecure requires --endpoint to specify the server address.")
        })?;
        let (client, _fingerprint) = connector::connect_tls_insecure(endpoint).await?;
        if !skip_preflight {
            run_http_version_preflight(client.clone(), console).await;
        }

        return Ok((client, endpoint.clone(), None));
    }

    let config = ClientConfig::load()?;
    let (context, ctx, endpoint) = resolve_context(cli, &config)?;
    let client = connector::connect(&ctx).await?;
    if !skip_preflight {
        run_http_version_preflight(client.clone(), console).await;
    }

    Ok((client, endpoint, Some(context)))
}

// Resolves the effective context and endpoint from CLI flags and config.
fn resolve_context(cli: &Cli, config: &ClientConfig) -> Result<(String, ServerContext, String)> {
    let context = cli
        .context
        .as_ref()
        .or(config.context.as_ref())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "No context configured. Run 'muakctl install' or 'muakctl context add' first."
            )
        })?
        .clone();

    let ctx = config.get_context(&context).ok_or_else(|| {
        anyhow::anyhow!(
            "Context '{context}' not found. Run 'muakctl context list' to see available contexts."
        )
    })?;
    let endpoint = cli.endpoint.as_deref().unwrap_or(&ctx.endpoint).to_owned();
    let mut effective = ctx.clone();
    effective.endpoint.clone_from(&endpoint);

    Ok((context, effective, endpoint))
}

/// Checks CLI vs server version over HTTP/2 JSON, ignoring fetch errors.
pub async fn run_http_version_preflight(mut client: Client, console: &Console) {
    let request = match api_http::client::empty_request(Method::Get, "/v1/version") {
        Ok(request) => request,
        Err(_error) => return,
    };

    if let Ok(info) = client.call::<Info>(request, PREFLIGHT_TIMEOUT).await {
        version::print_compat_warning(console, env!("CARGO_PKG_VERSION"), &info.version);
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use api::error::Code;

    #[test]
    fn preflight_timeout_matches_contract() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(super::PREFLIGHT_TIMEOUT, Duration::from_secs(30));
        assert_eq!(Code::Unavailable.http_status(), 503);
    }
}
