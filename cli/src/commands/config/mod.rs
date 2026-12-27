//! System config inspection and generation.

mod audit;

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
pub(crate) async fn handle(client: &mut Client, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::Generate => generate(client, console).await,
        Action::Get { from, output } => get(client, from, output, console).await,
        Action::History { limit } => audit::history(client, limit, console).await,
        Action::Diff { from, to } => audit::diff(client, from, to, console).await,
    }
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

pub(crate) async fn fetch_snapshot(client: &mut Client, update_id: &str) -> Result<String> {
    let path = format!("/v1/config/snapshots/{update_id}");
    let request = api_http::client::empty_request(Method::Get, &path)?;
    let Document { config } = client.call(request, REQUEST_TIMEOUT).await?;

    Ok(config)
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

    fn config_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        let body = match (parts.method.as_str(), parts.uri.path()) {
            ("GET", "/v1/config") => "current = true",
            ("GET", "/v1/config/default") => "default = true",
            ("GET", "/v1/config/snapshots/update-1") => "snapshot = true",
            _ => return core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        };

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Document {
                config: body.to_owned(),
            },
        ))
    }

    #[test]
    fn config_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }

    #[tokio::test]
    async fn config_commands_fetch_documents() {
        // ARRANGE
        let server = MockHttpServer::start(config_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let generate = handle(&mut client, Action::Generate, &console).await;
        let get = handle(
            &mut client,
            Action::Get {
                from: None,
                output: None,
            },
            &console,
        )
        .await;
        let snapshot = fetch_snapshot(&mut client, "update-1").await;

        // ASSERT
        generate.expect("generate should succeed");
        get.expect("get should succeed");
        assert_eq!(
            snapshot.expect("snapshot should succeed"),
            "snapshot = true"
        );
        server.shutdown().await;
    }
}
