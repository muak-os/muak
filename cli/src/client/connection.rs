//! Connection resolution and version preflight for legacy and HTTP commands.

use core::time::Duration;

use anyhow::Result;
use api::route::Method;
use api::version::Info;
use api_http::client::Client;
use config::user::{ClientConfig, ServerContext};
use tonic::transport::Channel;
use tui::console::Console;

use super::connector;
use crate::Cli;
use crate::commands::version;

// Fixed budget for version preflight so follow streams do not wait on
// command-level timeouts.
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(30);

/// A reconnectable HTTP/2 client source for long-running commands.
#[derive(Clone)]
pub(crate) enum Session {
    /// Reuses a fixed client, used by tests and single-connection commands.
    #[cfg(test)]
    Client(Client),
    /// Reconnects over mTLS from a server context.
    Context(ServerContext),
}

impl Session {
    /// Returns a client ready for one request, reconnecting for contexts.
    ///
    /// # Errors
    ///
    /// Returns an error when the TLS connection or HTTP/2 handshake fails.
    pub(crate) async fn connect(&self) -> Result<Client> {
        match *self {
            #[cfg(test)]
            Self::Client(ref client) => Ok(client.clone()),
            Self::Context(ref ctx) => connector::connect_http(ctx).await,
        }
    }
}

/// Resolves a legacy tonic connection from CLI flags, context, and config.
///
/// # Errors
///
/// Returns an error when the endpoint/context is missing or the connection
/// fails.
pub(crate) async fn resolve(
    cli: &Cli,
    timeout_secs: u64,
    skip_preflight: bool,
    console: &Console,
) -> Result<(Channel, String, Option<String>)> {
    if cli.insecure {
        let endpoint = cli.endpoint.as_ref().ok_or_else(|| {
            anyhow::anyhow!("--insecure requires --endpoint to specify the server address.")
        })?;
        let channel = connector::connect_tls_insecure(endpoint, timeout_secs)
            .await?
            .0;
        if !skip_preflight
            && let Ok((client, _fingerprint)) = connector::connect_http_insecure(endpoint).await
        {
            run_http_version_preflight(client, console).await;
        }

        return Ok((channel, endpoint.clone(), None));
    }

    let config = ClientConfig::load()?;
    let (context, ctx, endpoint) = resolve_context(cli, &config)?;
    let channel = connector::connect(&ctx, timeout_secs).await?;
    if !skip_preflight && let Ok(client) = connector::connect_http(&ctx).await {
        run_http_version_preflight(client, console).await;
    }

    Ok((channel, endpoint, Some(context)))
}

/// Resolves an HTTP/2 JSON client connection for migrated commands.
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
        let (client, _fingerprint) = connector::connect_http_insecure(endpoint).await?;
        if !skip_preflight {
            run_http_version_preflight(client.clone(), console).await;
        }

        return Ok((client, endpoint.clone(), None));
    }

    let config = ClientConfig::load()?;
    let (context, ctx, endpoint) = resolve_context(cli, &config)?;
    let client = connector::connect_http(&ctx).await?;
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
pub(crate) async fn run_http_version_preflight(mut client: Client, console: &Console) {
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
    use core::future::Ready;
    use core::time::Duration;

    use anyhow::Result;
    use api::error::{ApiError, Code};
    use api::version::Info;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::console::Console;
    use tui::output::Flags;

    fn version_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.uri.path() != "/v1/version" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected URI")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Info {
                version: "0.0.0-other".to_owned(),
            },
        ))
    }

    fn failing_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(Err(ApiError::unavailable("offline")))
    }

    #[tokio::test]
    async fn version_preflight_ignores_fetch_errors() {
        // ARRANGE
        let server = MockHttpServer::start(failing_handler).expect("start mock server");
        let client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        super::run_http_version_preflight(client, &console).await;

        // ASSERT
        server.shutdown().await;
    }

    #[tokio::test]
    async fn version_preflight_handles_successful_fetch() {
        // ARRANGE
        let server = MockHttpServer::start(version_handler).expect("start mock server");
        let client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        super::run_http_version_preflight(client, &console).await;

        // ASSERT
        server.shutdown().await;
    }

    #[test]
    fn preflight_timeout_matches_contract() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(super::PREFLIGHT_TIMEOUT, Duration::from_secs(30));
        assert_eq!(Code::Unavailable.http_status(), 503);
    }
}
