//! TOML boundary codec for JSON values, definitions, resource files and snapshots.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod resource;

pub mod convert;
pub mod definition;
pub mod failure;
pub mod persisted;

use reconcile_core::meta::ResourceDocument;
use reconcile_core::registry::Registry;

use crate::failure::ResourceFileError;

/// Parses a TOML resource instance file into resource documents using the live registry.
///
/// # Errors
///
/// Returns [`ResourceFileError::BadRequest`] for malformed TOML,
/// definition-shaped documents, wrong cardinality shapes, missing or mistyped
/// identity fields, or unsupported TOML values, and [`ResourceFileError::Invalid`]
/// for unknown API versions or tables, invalid names, or duplicate documents.
pub fn parse_resource_file(
    source: &str,
    registry: &Registry,
) -> Result<Vec<ResourceDocument>, ResourceFileError> {
    resource::parse_file(source, registry)
}
