//! Runtime error types re-exported from the shared client crates.

/// Error returned by an API call carrying its HTTP status and error envelope fields.
pub type ApiCallError = reconcile_client_unix::error::ApiCallError;

/// Error resolving a kind from the catalog.
pub type ResolveError = reconcile_client::error::ResolveError;

/// Error returned by runtime watcher, controller, executor, and API helper operations.
pub type RuntimeError = reconcile_client_unix::error::ClientError;
