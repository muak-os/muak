//! System config inspection and generation.

pub mod audit;

use core::time::Duration;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use api::provision::config::Document;
use api_http::client::provision;
use clap::Subcommand;
use tui::console::Console;

use crate::client::connection::Connection;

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
pub async fn handle(connection: &mut Connection, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::Generate => generate(connection, console).await,
        Action::Get { from, output } => get(connection, from, output, console).await,
        Action::History { limit } => audit::history(connection, limit, console).await,
        Action::Diff { from, to } => audit::diff(connection, from, to, console).await,
    }
}

/// Fetches a historical config snapshot by update identifier.
///
/// # Errors
///
/// Returns an error when the request cannot be built or fails.
pub async fn fetch_snapshot(connection: &mut Connection, update_id: &str) -> Result<String> {
    let client = connection.connect().await?;
    let Document { config } =
        provision::config_snapshot(client, update_id, REQUEST_TIMEOUT).await?;

    Ok(config)
}

async fn generate(connection: &mut Connection, console: &Console) -> Result<()> {
    let client = connection.connect().await?;
    let Document { config } = provision::default_config(client, REQUEST_TIMEOUT).await?;

    console.write(&config)?;

    Ok(())
}

async fn get(
    connection: &mut Connection,
    from: Option<String>,
    output: Option<PathBuf>,
    console: &Console,
) -> Result<()> {
    let config = match from.as_deref() {
        Some(update_id) => fetch_snapshot(connection, update_id).await?,
        None => fetch_current(connection).await?,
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

async fn fetch_current(connection: &mut Connection) -> Result<String> {
    let client = connection.connect().await?;
    let Document { config } = provision::config(client, REQUEST_TIMEOUT).await?;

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
