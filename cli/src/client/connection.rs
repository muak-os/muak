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
use crate::client::version_service::GetVersionRequest;
use crate::client::version_service::version_service_client::VersionServiceClient;
use crate::commands::version;

// Fixed budget for version preflight so follow streams do not wait on
// command-level timeouts.
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(30);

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
        if !skip_preflight {
            run_version_preflight(channel.clone(), console).await;
        }

        return Ok((channel, endpoint.clone(), None));
    }

    let config = ClientConfig::load()?;
    let (context, ctx, endpoint) = resolve_context(cli, &config)?;
    let channel = connector::connect(&ctx, timeout_secs).await?;
    if !skip_preflight {
        run_version_preflight(channel.clone(), console).await;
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

// Checks CLI vs server version over the legacy tonic channel.
async fn run_version_preflight(channel: Channel, console: &Console) {
    let client_ver = env!("CARGO_PKG_VERSION");
    let mut client = VersionServiceClient::new(channel);

    if let Ok(response) = client.get_version(GetVersionRequest {}).await {
        version::print_compat_warning(console, client_ver, &response.into_inner().version);
    }
}

// Checks CLI vs server version over HTTP/2 JSON, ignoring fetch errors.
async fn run_http_version_preflight(mut client: Client, console: &Console) {
    let request = match api_http::client::empty_request(Method::Get, "/v1/version") {
        Ok(request) => request,
        Err(_error) => return,
    };

    if let Ok(info) = client.call::<Info>(request, PREFLIGHT_TIMEOUT).await {
        version::print_compat_warning(console, env!("CARGO_PKG_VERSION"), &info.version);
    }
}
