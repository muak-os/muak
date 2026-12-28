//! Resource commands routed through `apid` to the reconciled HTTP API.

pub(crate) mod apply;
pub(crate) mod delete;
pub(crate) mod describe;
pub(crate) mod get;
mod render;
mod view;
pub(crate) mod watch;

use core::time::Duration;

use anyhow::{Context as _, Result};
use api_http::client::reconcile;
use reconcile_client::catalog::{Catalog, ResolvedKind};
use reconcile_client::error::ResolveError;
use serde_json::Value;

use crate::Commands;
use crate::client::connection::Connection;

pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const WATCH_TIMEOUT: Duration = Duration::from_hours(24);

/// Returns whether the command is one of the reconcile resource commands.
#[must_use = "the dispatch decision must be used"]
pub(crate) const fn owns(command: &Commands) -> bool {
    matches!(
        command,
        Commands::Apply { .. }
            | Commands::Get { .. }
            | Commands::Watch { .. }
            | Commands::Describe { .. }
            | Commands::Delete { .. }
    )
}

/// Dispatches one resource command variant through the shared connection.
///
/// # Errors
///
/// Returns command resolution, transport, response or formatting errors.
pub(crate) async fn dispatch(
    command: Commands,
    apply_body: Option<Vec<u8>>,
    connection: &mut Connection,
    console: &tui::console::Console,
) -> Result<()> {
    match command {
        Commands::Apply { file } => {
            let body = apply_body.with_context(|| format!("failed to read {}", file.display()))?;
            apply::handle(connection, &body, console).await
        }
        Commands::Get { resource, name } => {
            get::handle(connection, &resource, name.as_deref(), console).await
        }
        Commands::Watch { resource } => watch::handle(connection, &resource, console).await,
        Commands::Describe { resource, name } => {
            describe::handle(connection, &resource, &name, console).await
        }
        Commands::Delete { resource, name } => {
            delete::handle(connection, &resource, &name, console).await
        }
        Commands::Auth { .. }
        | Commands::Security { .. }
        | Commands::Service { .. }
        | Commands::Vm { .. }
        | Commands::Config { .. }
        | Commands::Rollback { .. }
        | Commands::Context { .. }
        | Commands::Install { .. }
        | Commands::Update { .. }
        | Commands::Reset { .. }
        | Commands::Reboot
        | Commands::Shutdown { .. }
        | Commands::Disks { .. }
        | Commands::Dmesg { .. }
        | Commands::Logs { .. }
        | Commands::Version => anyhow::bail!("resource command expected"),
    }
}

/// Resolves a collection alias to a kind through the server catalog.
///
/// # Errors
///
/// Returns transport, catalog decoding or unknown resource errors.
pub(crate) async fn resolve(connection: &mut Connection, alias: &str) -> Result<ResolvedKind> {
    let client = connection.connect().await?;
    let value = reconcile::catalog(client, REQUEST_TIMEOUT).await?;

    resolve_from_catalog(&value, alias)
}

fn resolve_from_catalog(catalog: &Value, alias: &str) -> Result<ResolvedKind> {
    let catalog = Catalog::parse(catalog)?;
    let kind = catalog
        .resolve_alias(alias)
        .ok_or_else(|| ResolveError::UnknownAlias(alias.to_owned()))?;

    Ok(kind.clone())
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use serde_json::json;

    use super::resolve_from_catalog;

    fn catalog_json() -> String {
        json!({
            "kinds": [{
                "api_version": "network.muak.dev/v1alpha1",
                "kind": "Link",
                "plural": "links",
                "singular": "link",
                "short_names": ["ln"],
                "status": true,
                "conditions": true,
                "cardinality": "many",
                "print_columns": ["Ready", "Admin"],
            }],
        })
        .to_string()
    }

    #[test]
    fn resolves_plural_singular_and_short_aliases() {
        // ARRANGE
        let catalog = catalog_json();
        let value: serde_json::Value = serde_json::from_str(&catalog).unwrap();

        // ACT
        let plural = resolve_from_catalog(&value, "links").unwrap();
        let singular = resolve_from_catalog(&value, "link").unwrap();
        let short = resolve_from_catalog(&value, "ln").unwrap();

        // ASSERT
        assert_eq!(plural.kind, "Link");
        assert_eq!(plural.plural, "links");
        assert_eq!(plural.api_version, "network.muak.dev/v1alpha1");
        assert_eq!(singular.kind, plural.kind);
        assert_eq!(short.kind, plural.kind);
    }

    #[test]
    fn unknown_alias_reports_the_wire_error_message() {
        // ARRANGE
        let catalog = catalog_json();
        let value: serde_json::Value = serde_json::from_str(&catalog).unwrap();

        // ACT
        let error = resolve_from_catalog(&value, "widgets").unwrap_err();

        // ASSERT
        assert_eq!(error.to_string(), "unknown resource 'widgets'");
    }

    #[test]
    fn malformed_catalog_reports_a_decode_error() {
        // ARRANGE
        let catalog = json!({"kinds": [{"api_version": "v1"}]});

        // ACT
        let error = resolve_from_catalog(&catalog, "links").unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("malformed catalog"), "{error}");
    }

    #[test]
    fn resource_timeouts_match_contract() {
        // ARRANGE

        // ACT
        let request = super::REQUEST_TIMEOUT;
        let watch = super::WATCH_TIMEOUT;

        // ASSERT
        assert_eq!(request, Duration::from_secs(30));
        assert_eq!(watch, Duration::from_hours(24));
        assert_eq!(watch.as_secs(), 86_400);
    }
}
