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
pub async fn fetch_server(client: &mut Client) -> Option<String> {
    let request = api_http::client::empty_request(Method::Get, "/v1/version").ok()?;

    client
        .call::<Info>(request, REQUEST_TIMEOUT)
        .await
        .ok()
        .map(|info| info.version)
}

/// Handles the `version` command: prints client/server versions and any warnings.
///
/// # Errors
///
/// Returns an error when output cannot be written.
pub async fn handle(client: &mut Client, console: &Console) -> Result<()> {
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
    use core::time::Duration;

    use api::error::Code;

    #[test]
    fn version_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(super::REQUEST_TIMEOUT, Duration::from_secs(30));
        assert_eq!(Code::Unavailable.http_status(), 503);
    }
}
