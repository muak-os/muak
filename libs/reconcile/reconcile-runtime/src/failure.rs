//! Runtime error types re-exported from the shared client crate.

/// Error returned by an API call carrying its HTTP status and error envelope fields.
pub type ApiCallError = reconcile_client::error::ApiCallError;

/// Error resolving a kind from the catalog.
pub type ResolveError = reconcile_client::error::ResolveError;

/// Error returned by runtime watcher, controller, executor, and API helper operations.
pub type RuntimeError = reconcile_client::error::ClientError;
