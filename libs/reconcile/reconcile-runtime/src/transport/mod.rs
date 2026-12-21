//! HTTP/2 Unix socket client re-exported from the shared client crate.

/// Connected reconcile API client requiring literal URI-safe ASCII resource names and tokens.
pub type ApiClient = reconcile_client_unix::transport::ApiClient;

/// One parsed list page.
pub type ListPage = reconcile_client_unix::transport::ListPage;

/// Complete list snapshot collected across all pages.
pub type ListSnapshot = reconcile_client_unix::transport::ListSnapshot;

/// Typed watch event stream.
pub type WatchStream = reconcile_client_unix::events::WatchStream;
