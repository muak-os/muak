//! System config inspection and generation.

pub mod audit;

use core::time::Duration;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use api::provision::config::Document;
use api::route::Method;
use api_http::client::Client;
use clap::Subcommand;
use tui::console::Console;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Subcommand)]
pub enum Action {
    Generate,
    Get {
        #[arg(long)]
        from: Option<String>,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    History {
        #[arg(long, short, default_value = "10")]
        limit: u32,
    },
    Diff {
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        to: Option<String>,
    },
}

/// Handles config subcommands.
///
/// # Errors
///
/// Returns an error when a request fails or output cannot be written.
pub async fn handle(client: &mut Client, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::Generate => generate(client, console).await,
        Action::Get { from, output } => get(client, from, output, console).await,
        Action::History { limit } => audit::history(client, limit, console).await,
        Action::Diff { from, to } => audit::diff(client, from, to, console).await,
    }
}

/// Fetches a historical config snapshot by update identifier.
///
/// # Errors
///
/// Returns an error when the request cannot be built or fails.
pub async fn fetch_snapshot(client: &mut Client, update_id: &str) -> Result<String> {
    let path = format!("/v1/config/snapshots/{update_id}");
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let Document { config } = client.call(request, REQUEST_TIMEOUT).await?;

    Ok(config)
}

async fn generate(client: &mut Client, console: &Console) -> Result<()> {
    let request = api_http::client::empty_request(Method::Get, "/v1/config/default")?;
    let Document { config } = client.call(request, REQUEST_TIMEOUT).await?;

    console.write(&config)?;

    Ok(())
}

async fn get(
    client: &mut Client,
    from: Option<String>,
    output: Option<PathBuf>,
    console: &Console,
) -> Result<()> {
    let config = match from.as_deref() {
        Some(update_id) => fetch_snapshot(client, update_id).await?,
        None => fetch_current(client).await?,
    };

    match output {
        Some(path) => {
            std::fs::write(&path, &config)
                .with_context(|| format!("Failed to write config to {}", path.display()))?;
            console.success(&format!("Config written to {}", path.display()))?;
        }
        None => console.write(&config)?,
    }

    Ok(())
}

async fn fetch_current(client: &mut Client) -> Result<String> {
    let request = api_http::client::empty_request(Method::Get, "/v1/config")?;
    let Document { config } = client.call(request, REQUEST_TIMEOUT).await?;

    Ok(config)
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::REQUEST_TIMEOUT;

    #[test]
    fn config_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }
}
