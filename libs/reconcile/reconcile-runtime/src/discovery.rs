//! Catalog kind resolution re-exported from the shared client crate.

/// Resource cardinality declared by a kind definition.
pub type Cardinality = reconcile_client::catalog::Cardinality;

/// Catalog of kinds returned by the API.
pub type Catalog = reconcile_client::catalog::Catalog;

/// Resolved kind metadata returned by `GET /apis`.
pub type ResolvedKind = reconcile_client::catalog::ResolvedKind;
