//! Muak API HTTP/2 JSON and NDJSON transport helpers.

#![warn(missing_docs)]

pub mod body;
pub mod client;
mod error;
pub mod header;
pub mod json;
pub mod ndjson;
pub mod query;
pub mod server;
pub mod upload;

/// Maximum JSON request or response body size.
pub const MAX_JSON_BODY: usize = 4 * 1024 * 1024;

/// Maximum raw upload request body size.
pub const MAX_UPLOAD_BODY: u64 = 16 * 1024 * 1024 * 1024;

/// Maximum error response body size read by clients.
pub const MAX_ERROR_BODY: usize = 64 * 1024;
