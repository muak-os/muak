//! Connection resolution, reconnectable HTTP/2 client, and version preflight.

use core::time::Duration;

use anyhow::{Context as _, Error as AnyhowError, Result};
use api::error::{ApiError, Code};
use api_http::client::{Client, system};
use config::user::{ClientConfig, ServerContext};
use tui::console::Console;

use super::connector;
use crate::Cli;
use crate::commands::version;

// Fixed budget for version preflight so follow streams do not wait on
// command-level timeouts.
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(30);

enum Source {
    Client(Client),
    Context(ServerContext),
    Pinned {
        endpoint: String,
        server_fingerprint: String,
    },
}

/// A reconnectable HTTP/2 connection with a cached client.
pub struct Connection {
    source: Source,
    client: Option<Client>,
}

impl Connection {
    /// Wraps a fixed client, used by tests and single-connection commands.
    #[must_use = "the connection must be kept to issue requests"]
    pub fn client(client: Client) -> Self {
        Self {
            source: Source::Client(client.clone()),
            client: Some(client),
        }
    }

    /// Creates a connection that connects over mTLS from a server context on demand.
    #[must_use = "the connection must be kept to issue requests"]
    pub const fn context(ctx: ServerContext) -> Self {
        Self {
            source: Source::Context(ctx),
            client: None,
        }
    }

    /// Creates a connection that reconnects over pinned TLS during enrollment.
    #[must_use = "the connection must be kept to issue requests"]
    pub const fn pinned(endpoint: String, server_fingerprint: String) -> Self {
        Self {
            source: Source::Pinned {
                endpoint,
                server_fingerprint,
            },
            client: None,
        }
    }

    /// Returns whether a client is currently cached.
    #[must_use = "the connection state must be checked"]
    pub const fn is_connected(&self) -> bool {
        self.client.is_some()
    }

    /// Returns a connected client, reconnecting when the cached one is invalid.
    ///
    /// # Errors
    ///
    /// Returns an error when the TLS connection or HTTP/2 handshake fails.
    pub async fn connect(&mut self) -> Result<&mut Client> {
        let needs_connect = match self.source {
            Source::Client(_) => self.client.is_none(),
            Source::Context(_) | Source::Pinned { .. } => {
                self.client.as_ref().is_none_or(|client| !client.is_ready())
            }
        };

        if needs_connect {
            let client = self.open().await?;
            self.client = Some(client);
        }

        self.client
            .as_mut()
            .context("Connection client unavailable")
    }

    /// Drops the cached client and forces a fresh connection.
    ///
    /// # Errors
    ///
    /// Returns an error when the TLS connection or HTTP/2 handshake fails.
    pub async fn reconnect(&mut self) -> Result<&mut Client> {
        self.disconnect();

        self.connect().await
    }

    /// Drops the cached client so the next connect re-establishes it.
    pub fn disconnect(&mut self) {
        self.client = None;
    }

    async fn open(&self) -> Result<Client> {
        match self.source {
            Source::Client(ref client) => Ok(client.clone()),
            Source::Context(ref ctx) => connector::connect(ctx).await,
            Source::Pinned {
                ref endpoint,
                ref server_fingerprint,
            } => connector::connect_tls_pinned(endpoint, server_fingerprint).await,
        }
    }
}

/// Resolved HTTP connection, endpoint, and configuration for a CLI command.
pub(crate) struct ResolvedHttp {
    pub(crate) connection: Connection,
    pub(crate) endpoint: String,
    pub(crate) context_name: Option<String>,
    pub(crate) config: Option<ClientConfig>,
}

/// Returns true when the error chain carries a retryable transport API error.
#[must_use = "the retry decision must be checked"]
pub fn is_transport_error(error: &AnyhowError) -> bool {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ApiError>())
        .is_some_and(|error| matches!(error.code(), Code::Unavailable | Code::Timeout))
}

/// Checks CLI vs server version over HTTP/2 JSON, ignoring fetch errors.
pub async fn run_http_version_preflight(connection: &mut Connection, console: &Console) {
    let Ok(client) = connection.connect().await else {
        return;
    };

    if let Ok(info) = system::version(client, PREFLIGHT_TIMEOUT).await {
        version::print_compat_warning(console, env!("CARGO_PKG_VERSION"), &info.version);
    }
}

/// Resolves an HTTP/2 JSON connection and context for CLI commands.
///
/// # Errors
///
/// Returns an error when the endpoint/context is missing or the TLS/HTTP2
/// connection fails.
pub(crate) async fn resolve_http(
    cli: &Cli,
    skip_preflight: bool,
    console: &Console,
) -> Result<ResolvedHttp> {
    if cli.insecure {
        let endpoint = cli.endpoint.as_ref().ok_or_else(|| {
            anyhow::anyhow!("--insecure requires --endpoint to specify the server address.")
        })?;
        let (client, _fingerprint) = connector::connect_tls_insecure(endpoint).await?;
        let mut connection = Connection::client(client);
        if !skip_preflight {
            run_http_version_preflight(&mut connection, console).await;
        }

        return Ok(ResolvedHttp {
            connection,
            endpoint: endpoint.clone(),
            context_name: None,
            config: None,
        });
    }

    let config = ClientConfig::load()?;
    let (context_name, ctx, endpoint) = resolve_context(cli, &config)?;
    let mut connection = Connection::context(ctx);
    connection.connect().await?;
    if !skip_preflight {
        run_http_version_preflight(&mut connection, console).await;
    }

    Ok(ResolvedHttp {
        connection,
        endpoint,
        context_name: Some(context_name),
        config: Some(config),
    })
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
