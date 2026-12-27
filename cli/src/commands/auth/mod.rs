//! Authentication commands for certificate management (admin only).

pub(crate) mod enroll;

use core::time::Duration;

use anyhow::{Context as _, Result};
use api::auth::{ApproveCsrRequest, ApproveCsrResponse, PendingCsrs, Users};
use api::route::Method;
use api_http::client::Client;
use clap::Subcommand;
use tui::console::Console;
use tui::style::Role;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Subcommand)]
pub enum Action {
    Requests,
    Approve {
        fingerprint: String,
        #[arg(long, default_value = "system:read")]
        permissions: String,
    },
    Revoke {
        fingerprint: String,
    },
    List,
}

/// Handles authentication commands.
pub(crate) async fn handle(client: &mut Client, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::Requests => requests(client, console).await,
        Action::Approve {
            fingerprint,
            permissions,
        } => approve(client, &fingerprint, &permissions, console).await,
        Action::Revoke { fingerprint } => revoke(client, &fingerprint, console).await,
        Action::List => list(client, console).await,
    }
}

async fn requests(client: &mut Client, console: &Console) -> Result<()> {
    let request = api_http::client::empty_request(Method::Get, "/v1/auth/csrs")?;
    let PendingCsrs { csrs } = client
        .call(request, REQUEST_TIMEOUT)
        .await
        .context("Failed to list pending CSRs")?;

    if csrs.is_empty() {
        console.line(Role::Info, "No pending authentication requests.")?;

        return Ok(());
    }

    let count = csrs.len().to_string();
    console.write(&format!(
        "{} pending authentication request(s):\n\n",
        console.paint(&count, Role::Accent)
    ))?;

    for csr in csrs {
        let display_fp = short_fingerprint(&csr.fingerprint);
        console.write(&format!(
            "  {} (submitted: {})\n",
            console.paint(display_fp, Role::Highlight),
            csr.submitted_at
        ))?;
    }

    console.write(&format!(
        "\nTo approve: {} <fingerprint> --permissions admin\n",
        console.paint("muakctl auth approve", Role::Positive)
    ))?;

    Ok(())
}

async fn approve(
    client: &mut Client,
    fingerprint: &str,
    permissions: &str,
    console: &Console,
) -> Result<()> {
    let perms: Vec<String> = permissions
        .split(',')
        .map(|perm| perm.trim().to_owned())
        .collect();

    let request = api_http::client::empty_request(Method::Get, "/v1/auth/csrs")?;
    let PendingCsrs { csrs } = client
        .call(request, REQUEST_TIMEOUT)
        .await
        .context("Failed to list pending CSRs")?;
    let Some(full_fingerprint) =
        resolve_match(&csrs, fingerprint, |csr| &csr.fingerprint, console)?
    else {
        return Ok(());
    };

    let short_fp = short_fingerprint(&full_fingerprint).to_owned();
    console.write(&format!(
        "Approving CSR: {}\n",
        console.paint(&short_fp, Role::Highlight)
    ))?;
    console.line(Role::Info, &format!("Permissions: {perms:?}"))?;

    let path = format!("/v1/auth/csrs/{full_fingerprint}/approve");
    let request = api_http::client::json_request(
        Method::Post,
        &path,
        &ApproveCsrRequest { permissions: perms },
    )?;
    let _: ApproveCsrResponse = client
        .call(request, REQUEST_TIMEOUT)
        .await
        .context("Failed to approve CSR")?;

    console.write("\n")?;
    console.success("Certificate issued!")?;

    Ok(())
}

async fn revoke(client: &mut Client, fingerprint: &str, console: &Console) -> Result<()> {
    let request = api_http::client::empty_request(Method::Get, "/v1/auth/users")?;
    let Users { users, .. } = client
        .call(request, REQUEST_TIMEOUT)
        .await
        .context("Failed to list users")?;
    let Some(full_fingerprint) =
        resolve_match(&users, fingerprint, |user| &user.fingerprint, console)?
    else {
        return Ok(());
    };

    let short_fp = short_fingerprint(&full_fingerprint).to_owned();
    console.write(&format!(
        "Revoking certificate: {}\n",
        console.paint(&short_fp, Role::Highlight)
    ))?;

    let path = format!("/v1/auth/users/{full_fingerprint}");
    let request = api_http::client::empty_request(Method::Delete, &path)?;
    client
        .call_empty(request, REQUEST_TIMEOUT)
        .await
        .context("Failed to revoke certificate")?;

    console.success("Certificate revoked.")?;

    Ok(())
}

async fn list(client: &mut Client, console: &Console) -> Result<()> {
    let request = api_http::client::empty_request(Method::Get, "/v1/auth/users")?;
    let inner: Users = client
        .call(request, REQUEST_TIMEOUT)
        .await
        .context("Failed to list users")?;

    if inner.users.is_empty() {
        console.line(Role::Info, "No authorized users.")?;
    } else {
        let count = inner.users.len().to_string();
        console.write(&format!(
            "{} authorized user(s):\n\n",
            console.paint(&count, Role::Accent)
        ))?;

        for user in &inner.users {
            let display_fp = short_fingerprint(&user.fingerprint);
            let perms = user.permissions.join(", ");
            console.write(&format!(
                "  {} [{}]\n",
                console.paint(display_fp, Role::Positive),
                console.paint(&perms, Role::Muted)
            ))?;
        }
    }

    if !inner.revoked_fingerprints.is_empty() {
        let count = inner.revoked_fingerprints.len().to_string();
        console.write(&format!(
            "\n{} revoked certificate(s):\n",
            console.paint(&count, Role::Negative)
        ))?;

        for fp in &inner.revoked_fingerprints {
            let display_fp = short_fingerprint(fp);
            console.write(&format!("  {}\n", console.paint(display_fp, Role::Muted)))?;
        }
    }

    Ok(())
}

fn resolve_match<T, F>(
    items: &[T],
    prefix: &str,
    key: F,
    console: &Console,
) -> Result<Option<String>>
where
    F: Fn(&T) -> &str,
{
    let matching: Vec<&T> = items
        .iter()
        .filter(|item| key(item).starts_with(prefix))
        .collect();

    match matching.len() {
        0 => {
            console.error(&format!("No entry matches '{prefix}'"))?;

            Ok(None)
        }
        1 => Ok(matching.first().map(|item| key(item).to_owned())),
        _ => {
            console.error(&format!(
                "Multiple entries match '{prefix}'. Please be more specific:"
            ))?;
            for item in matching {
                console.line(Role::Info, &format!("  {}", key(item)))?;
            }

            Ok(None)
        }
    }
}

fn short_fingerprint(fp: &str) -> &str {
    fp.get(..16).unwrap_or(fp)
}

#[cfg(test)]
mod tests {
    use core::future::Ready;

    use api::auth::{PendingCsr, SubmitCsrResponse, User};
    use api::error::ApiError;
    use api_http::body::Body;
    use hyper::body::Incoming;
    use hyper::{Request, Response, StatusCode};
    use muakctl_test_common::http::MockHttpServer;
    use tui::output::Flags;

    use super::*;

    fn map_handler(request: Request<Incoming>) -> Ready<Result<Response<Body>, ApiError>> {
        let (parts, _body) = request.into_parts();

        match (parts.method.as_str(), parts.uri.path()) {
            ("POST", "/v1/auth/csrs") => core::future::ready(api_http::json::response(
                StatusCode::CREATED,
                &SubmitCsrResponse {
                    fingerprint: "fp".to_owned(),
                },
            )),
            ("GET", "/v1/auth/csrs") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &PendingCsrs {
                    csrs: vec![PendingCsr {
                        fingerprint: "abcdef1234567890".to_owned(),
                        submitted_at: "1".to_owned(),
                    }],
                },
            )),
            ("POST", "/v1/auth/csrs/abcdef1234567890/approve") => {
                core::future::ready(api_http::json::response(
                    StatusCode::OK,
                    &ApproveCsrResponse {
                        cert_pem: "cert".to_owned(),
                    },
                ))
            }
            ("GET", "/v1/auth/users") => core::future::ready(api_http::json::response(
                StatusCode::OK,
                &Users {
                    users: vec![User {
                        fingerprint: "abcdef1234567890".to_owned(),
                        permissions: vec!["admin".to_owned()],
                    }],
                    revoked_fingerprints: vec![],
                },
            )),
            ("DELETE", "/v1/auth/users/abcdef1234567890") => {
                core::future::ready(Ok(api_http::json::no_content()))
            }
            _ => core::future::ready(Err(ApiError::invalid_request("unexpected request"))),
        }
    }

    #[test]
    fn auth_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }

    #[tokio::test]
    async fn auth_commands_use_typed_http_endpoints() {
        // ARRANGE
        let server = MockHttpServer::start(map_handler).expect("start mock server");
        let mut client = server.connect().await.expect("connect mock server");
        let console = Console::detect(Flags::default());

        // ACT
        let submitted = enroll::submit_csr(&mut client, "csr".to_owned()).await;
        let requests = handle(&mut client, Action::Requests, &console).await;
        let approve = handle(
            &mut client,
            Action::Approve {
                fingerprint: "abcdef".to_owned(),
                permissions: "admin".to_owned(),
            },
            &console,
        )
        .await;
        let list = handle(&mut client, Action::List, &console).await;
        let revoke = handle(
            &mut client,
            Action::Revoke {
                fingerprint: "abcdef".to_owned(),
            },
            &console,
        )
        .await;

        // ASSERT
        assert_eq!(submitted.expect("submit").fingerprint, "fp");
        requests.expect("requests");
        approve.expect("approve");
        list.expect("list");
        revoke.expect("revoke");
        server.shutdown().await;
    }
}
