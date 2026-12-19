//! Application wiring shared by the generic network controller and executor binaries.

pub mod controller;
mod convert;
pub mod executor;
mod settings;

use core::time::Duration;
use std::path::{Path, PathBuf};

use reconcile_runtime::discovery::{Catalog, ResolvedKind};
use reconcile_runtime::failure::RuntimeError;
use reconcile_runtime::transport::ApiClient;

use crate::registry::Selector;

const INITIAL_RETRY_MS: u64 = 100;
const MAX_RETRY_MS: u64 = 5000;

/// Returns the configured reconcile API socket path.
#[must_use = "the socket path must be used to connect"]
pub fn socket_path() -> PathBuf {
    settings::socket_path()
}

/// Resolves every selector from the catalog, retrying until the reconcile socket is available.
///
/// # Errors
///
/// Returns [`RuntimeError`] on non-Io failures: when the catalog is malformed or a selector is
/// not registered. [`RuntimeError::Io`] failures (socket unavailable or transport errors) are
/// retried with backoff until the catalog resolves successfully.
pub async fn resolve_kinds(
    socket: &Path,
    selectors: &[Selector],
) -> Result<Vec<ResolvedKind>, RuntimeError> {
    let mut delay_ms = INITIAL_RETRY_MS;

    loop {
        match resolve_once(socket, selectors).await {
            Ok(kinds) => return Ok(kinds),
            Err(error) if is_retryable(&error) => {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                delay_ms = delay_ms.saturating_mul(2).min(MAX_RETRY_MS);
            }
            Err(error) => return Err(error),
        }
    }
}

async fn resolve_once(
    socket: &Path,
    selectors: &[Selector],
) -> Result<Vec<ResolvedKind>, RuntimeError> {
    let mut client = ApiClient::connect(socket).await?;
    let catalog = client.catalog().await?;

    resolve_from_catalog(&catalog, selectors)
}

fn resolve_from_catalog(
    catalog: &Catalog,
    selectors: &[Selector],
) -> Result<Vec<ResolvedKind>, RuntimeError> {
    let mut kinds = Vec::with_capacity(selectors.len());
    for selector in selectors {
        kinds.push(
            catalog
                .resolve(selector.api_version(), selector.kind())?
                .clone(),
        );
    }

    Ok(kinds)
}

const fn is_retryable(error: &RuntimeError) -> bool {
    matches!(error, RuntimeError::Io(_))
}

#[cfg(test)]
mod tests {
    use reconcile_runtime::discovery::{Catalog, ResolvedKind};
    use reconcile_runtime::failure::{ResolveError, RuntimeError};
    use serde_json::json;

    use super::{is_retryable, resolve_from_catalog};
    use crate::registry::Selector;

    const FIRST: Selector = Selector::new("test.example/v1", "First");
    const SECOND: Selector = Selector::new("test.example/v2", "Second");

    fn catalog() -> Catalog {
        Catalog::parse(&json!({
            "kinds": [
                {
                    "api_version": "test.example/v1",
                    "kind": "First",
                    "plural": "firsts",
                    "singular": "first",
                    "short_names": [],
                    "status": true,
                    "conditions": true,
                    "cardinality": "many",
                    "print_columns": []
                },
                {
                    "api_version": "test.example/v2",
                    "kind": "Second",
                    "plural": "seconds",
                    "singular": "second",
                    "short_names": [],
                    "status": true,
                    "conditions": true,
                    "cardinality": "many",
                    "print_columns": []
                }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn resolves_multiple_selectors_in_registration_order() {
        // ARRANGE
        let catalog = catalog();
        let selectors = [SECOND, FIRST];

        // ACT
        let kinds = resolve_from_catalog(&catalog, &selectors).unwrap();

        // ASSERT
        assert_eq!(
            kinds,
            vec![
                ResolvedKind {
                    api_version: String::from("test.example/v2"),
                    kind: String::from("Second"),
                    plural: String::from("seconds"),
                    singular: String::from("second"),
                    short_names: Vec::new(),
                    status: true,
                    conditions: true,
                    cardinality: reconcile_runtime::discovery::Cardinality::Many,
                    print_columns: Vec::new(),
                },
                ResolvedKind {
                    api_version: String::from("test.example/v1"),
                    kind: String::from("First"),
                    plural: String::from("firsts"),
                    singular: String::from("first"),
                    short_names: Vec::new(),
                    status: true,
                    conditions: true,
                    cardinality: reconcile_runtime::discovery::Cardinality::Many,
                    print_columns: Vec::new(),
                },
            ]
        );
    }

    #[test]
    fn unknown_selector_propagates_non_io_error() {
        // ARRANGE
        let catalog = catalog();
        let unknown_kind = [Selector::new("test.example/v1", "Missing")];
        let unknown_version = [Selector::new("test.example/v9", "First")];

        // ACT
        let kind_error = resolve_from_catalog(&catalog, &unknown_kind).unwrap_err();
        let version_error = resolve_from_catalog(&catalog, &unknown_version).unwrap_err();

        // ASSERT
        assert!(matches!(
            kind_error,
            RuntimeError::Resolve(ResolveError::UnknownKind { .. })
        ));
        assert!(matches!(
            version_error,
            RuntimeError::Resolve(ResolveError::UnknownApiVersion(_))
        ));
        assert!(!is_retryable(&kind_error));
        assert!(!is_retryable(&version_error));
    }

    #[test]
    fn classifies_only_io_errors_as_retryable() {
        // ARRANGE
        let io_error = RuntimeError::Io(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "socket unavailable",
        ));
        let resolve_error =
            RuntimeError::Resolve(ResolveError::UnknownApiVersion(String::from("v1")));
        let json_error =
            RuntimeError::Json(serde_json::from_str::<serde_json::Value>("not json").unwrap_err());

        // ACT
        let flags = [
            is_retryable(&io_error),
            is_retryable(&resolve_error),
            is_retryable(&json_error),
        ];

        // ASSERT
        assert_eq!(flags, [true, false, false]);
    }
}
