//! Shared HTTP/2 JSON and NDJSON transport helpers.

#![warn(missing_docs)]
#![expect(
    clippy::pub_use,
    reason = "the API contract requires crate-root re-exports of transport types and helpers"
)]

pub mod body;
pub mod client;
pub mod error;
pub mod json;
pub mod ndjson;
pub mod query;
pub mod server;
pub mod upload;

pub use api::error::{Code, Error};
pub use body::Body;
pub use client::Client;
pub use error::response as error_response;
pub use json::{
    empty_response, expect as expect_json, expect_empty, no_content, read as read_json,
    response as json_response,
};
pub use ndjson::{JsonLines, expect as expect_ndjson, response as ndjson_response};

/// Maximum JSON request or response body size.
pub const MAX_JSON_BODY: usize = 4 * 1024 * 1024;

/// Maximum raw upload request body size.
pub const MAX_UPLOAD_BODY: u64 = 16 * 1024 * 1024 * 1024;

/// Maximum error response body size read by clients.
pub const MAX_ERROR_BODY: usize = 64 * 1024;
