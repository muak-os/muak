//! Authentication commands for certificate management (admin only).

pub mod enroll;

use core::time::Duration;

use anyhow::{Context as _, Result};
use api::auth::{ApproveCsrRequest, ApproveCsrResponse, PendingCsrs, Users};
use api_http::client::auth;
use clap::Subcommand;
use tui::console::Console;
use tui::style::Role;

use crate::client::connection::Connection;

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
///
/// # Errors
///
/// Returns an error when a request fails or output cannot be written.
pub async fn handle(connection: &mut Connection, action: Action, console: &Console) -> Result<()> {
    match action {
        Action::Requests => requests(connection, console).await,
        Action::Approve {
            fingerprint,
            permissions,
        } => approve(connection, &fingerprint, &permissions, console).await,
        Action::Revoke { fingerprint } => revoke(connection, &fingerprint, console).await,
        Action::List => list(connection, console).await,
    }
}

async fn requests(connection: &mut Connection, console: &Console) -> Result<()> {
    let client = connection.connect().await?;
    let PendingCsrs { csrs } = auth::list_pending_csrs(client, REQUEST_TIMEOUT)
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
    connection: &mut Connection,
    fingerprint: &str,
    permissions: &str,
    console: &Console,
) -> Result<()> {
    let perms: Vec<String> = permissions
        .split(',')
        .map(|perm| perm.trim().to_owned())
        .collect();

    let client = connection.connect().await?;
    let PendingCsrs { csrs } = auth::list_pending_csrs(client, REQUEST_TIMEOUT)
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

    let _: ApproveCsrResponse = auth::approve_csr(
        client,
        &full_fingerprint,
        &ApproveCsrRequest { permissions: perms },
        REQUEST_TIMEOUT,
    )
    .await
    .context("Failed to approve CSR")?;

    console.write("\n")?;
    console.success("Certificate issued!")?;

    Ok(())
}

async fn revoke(connection: &mut Connection, fingerprint: &str, console: &Console) -> Result<()> {
    let client = connection.connect().await?;
    let Users { users, .. } = auth::list_users(client, REQUEST_TIMEOUT)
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

    auth::revoke_user(client, &full_fingerprint, REQUEST_TIMEOUT)
        .await
        .context("Failed to revoke certificate")?;

    console.success("Certificate revoked.")?;

    Ok(())
}

async fn list(connection: &mut Connection, console: &Console) -> Result<()> {
    let client = connection.connect().await?;
    let inner: Users = auth::list_users(client, REQUEST_TIMEOUT)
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
    use core::time::Duration;

    use super::REQUEST_TIMEOUT;

    #[test]
    fn auth_timeout_is_thirty_seconds() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(30));
    }
}
