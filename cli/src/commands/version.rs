//! Prints client and server version with compatibility status.

use core::time::Duration;

use anyhow::Result;
use api::route::Method;
use api::version::Info;
use api_http::client::Client;
use config::version::CompatibilityStatus;
use tui::console::Console;
use tui::style::Role;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Fetches the server version string over HTTP/2 JSON.
pub(crate) async fn fetch_server(client: &mut Client) -> Option<String> {
    let request = api_http::client::empty_request(Method::Get, "/v1/version").ok()?;

    client
        .call::<Info>(request, REQUEST_TIMEOUT)
        .await
        .ok()
        .map(|info| info.version)
}

/// Handles the `version` command: prints client/server versions and any warnings.
pub(crate) async fn handle(client: &mut Client, console: &Console) -> Result<()> {
    let client_ver = env!("CARGO_PKG_VERSION");
    console.write(&format!(
        "{} {}\n",
        console.paint("Client:", Role::Label),
        client_ver
    ))?;

    match fetch_server(client).await {
        None => {
            console
                .warn("server does not support version reporting (consider updating the server)")?;
        }
        Some(ref server_ver) => {
            console.write(&format!(
                "{} {}\n",
                console.paint("Server:", Role::Label),
                server_ver
            ))?;
            print_compat_warning(console, client_ver, server_ver);
        }
    }

    Ok(())
}

/// Prints a warning to stderr if versions are not identical.
pub(crate) fn print_compat_warning(console: &Console, client_ver: &str, server_ver: &str) {
    if client_ver == server_ver {
        return;
    }

    let msg = match config::version::check_compatibility(client_ver, server_ver) {
        CompatibilityStatus::Compatible => return,
        CompatibilityStatus::MinorDrift { cli_newer: true } => {
            format!(
                "server version {server_ver} is older than client {client_ver}; consider updating the server"
            )
        }
        CompatibilityStatus::MinorDrift { cli_newer: false } => {
            format!(
                "client version {client_ver} is older than server {server_ver}; consider updating muakctl"
            )
        }
        CompatibilityStatus::MajorMismatch { cli_newer: true } => {
            format!(
                "significant version mismatch: server {server_ver} vs client {client_ver} \
                 (major version differs), API compatibility not guaranteed; \
                 consider updating the server"
            )
        }
        CompatibilityStatus::MajorMismatch { cli_newer: false } => {
            format!(
                "significant version mismatch: client {client_ver} vs server {server_ver} \
                 (major version differs), API compatibility not guaranteed; \
                 consider updating muakctl"
            )
        }
    };

    drop(console.warn(&msg));
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::error::{ApiError, Code};
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

    fn version_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();
        if parts.method.as_str() != "GET" || parts.uri.path() != "/v1/version" {
            return core::future::ready(Err(ApiError::invalid_request("unexpected request")));
        }

        core::future::ready(api_http::json::response(
            StatusCode::OK,
            &Info {
                version: "v1.2.3".to_owned(),
            },
        ))
    }

    fn failing_handler(_request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        core::future::ready(Err(ApiError::unavailable("offline")))
    }

    #[test]
    fn version_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
        assert_eq!(Code::Unavailable.http_status(), 503);
    }

    #[tokio::test]
    async fn version_command_reads_typed_info() {
        // ARRANGE
        let server = MockHttpServer::start(version_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let version = fetch_server(&mut client).await;
        let result = handle(&mut client, &console).await;

        // ASSERT
        assert_eq!(version.as_deref(), Some("v1.2.3"));
        result.expect("version command should succeed");
        server.shutdown().await;
    }

    #[tokio::test]
    async fn version_command_tolerates_fetch_errors() {
        // ARRANGE
        let server = MockHttpServer::start(failing_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");

        // ACT
        let version = fetch_server(&mut client).await;

        // ASSERT
        assert!(version.is_none());
        server.shutdown().await;
    }
}
