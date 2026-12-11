//! Resource commands backed by the reconciled Unix socket.

pub mod apply;
pub mod delete;
pub mod describe;
pub mod get;
pub mod watch;

use std::path::Path;

use anyhow::Result;
use clap::ValueEnum;
use reconcile_api::remote::Client;
use reconcile_core::definition::Definition;

/// Output format selected for a resource command.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    /// Aligned text table.
    Table,
    /// Pretty-printed JSON.
    Json,
}

/// Returns the definition matching a plural, singular, short name, or kind.
///
/// The comparison is case-insensitive so `link`, `links`, `ln`, and `Link` all
/// resolve to the same definition.
pub(crate) fn definition(resource: &str) -> Option<&'static Definition> {
    net_resource::definition::DEFINITIONS
        .iter()
        .find(|definition| {
            definition.plural.eq_ignore_ascii_case(resource)
                || definition.singular.eq_ignore_ascii_case(resource)
                || definition
                    .short_names
                    .iter()
                    .any(|short| short.eq_ignore_ascii_case(resource))
                || definition.kind.as_str().eq_ignore_ascii_case(resource)
        })
}

/// Returns the definition for `resource` or fails with a user-facing message.
///
/// # Errors
///
/// Returns an error naming the accepted kinds when no definition matches
/// `resource`.
pub fn lookup(resource: &str) -> Result<&'static Definition> {
    definition(resource).ok_or_else(|| {
        let accepted = net_resource::definition::DEFINITIONS
            .iter()
            .map(|definition| definition.plural)
            .collect::<Vec<_>>()
            .join(", ");

        anyhow::anyhow!("unknown resource kind: {resource} (accepted: {accepted})")
    })
}

/// Connects to the reconciled socket.
///
/// # Errors
///
/// Returns an error when the socket cannot be reached or the HTTP/2 handshake
/// fails.
pub(crate) async fn connect(socket: &Path) -> Result<Client> {
    Client::connect(socket)
        .await
        .map_err(|error| anyhow::anyhow!("cannot connect to {}: {error}", socket.display()))
}
