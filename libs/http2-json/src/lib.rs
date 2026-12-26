//! Shared HTTP/2 JSON and NDJSON transport helpers.

#![warn(missing_docs)]

pub mod body;
pub mod client;
pub mod error;
pub mod json;
pub mod ndjson;
pub mod query;
pub mod server;
pub mod upload;

use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::mpsc;

/// Maximum JSON request or response body size.
pub const MAX_JSON_BODY: usize = 4 * 1024 * 1024;

/// Maximum raw upload request body size.
pub const MAX_UPLOAD_BODY: u64 = 16 * 1024 * 1024 * 1024;

/// Maximum error response body size read by clients.
pub const MAX_ERROR_BODY: usize = 64 * 1024;

/// Error code returned by API operations.
pub type Code = api::error::Code;

/// Error returned by API operations.
pub type ApiError = api::error::ApiError;

/// Concrete body used by HTTP/2 JSON requests and responses.
pub type Body = body::Body;

/// Cloneable HTTP/2 client with no default request timeout.
pub type Client = client::Client;

/// Incremental JSON-lines decoder over an HTTP/2 response body.
pub type JsonLines = ndjson::JsonLines;

/// Builds a JSON error response with the status assigned to the error code.
#[must_use = "the error response must be sent to the caller"]
pub fn error_response(error: &ApiError) -> Response<Body> {
    error::response(error)
}

/// Builds a JSON response with the given status code.
///
/// # Errors
///
/// Returns an internal error when the body cannot be serialized.
pub fn json_response<T: Serialize>(
    status: StatusCode,
    body: &T,
) -> Result<Response<Body>, ApiError> {
    json::response(status, body)
}

/// Builds a response with an empty body and no content type.
#[must_use = "the response must be sent to the caller"]
pub fn empty_response(status: StatusCode) -> Response<Body> {
    json::empty_response(status)
}

/// Builds a `204 No Content` response without a body or content type.
#[must_use = "the response must be sent to the caller"]
pub fn no_content() -> Response<Body> {
    json::no_content()
}

/// Reads and decodes a JSON request body.
///
/// # Errors
///
/// Returns `UnsupportedMediaType` when the content type is not
/// `application/json`, `RequestTooLarge` when the body exceeds
/// [`MAX_JSON_BODY`], and `InvalidRequest` for body read or decoding failures.
pub async fn read_json<T: DeserializeOwned>(req: Request<Incoming>) -> Result<T, ApiError> {
    json::read(req).await
}

/// Decodes a successful JSON response or a bounded JSON error response.
///
/// # Errors
///
/// Returns the decoded HTTP error for non-success statuses, or a decoding or
/// body error for invalid successful responses.
pub async fn expect_json<T: DeserializeOwned>(resp: Response<Incoming>) -> Result<T, ApiError> {
    json::expect(resp).await
}

/// Accepts any successful response or decodes the HTTP error response.
///
/// # Errors
///
/// Returns the decoded HTTP error for non-success statuses.
pub async fn expect_empty(resp: Response<Incoming>) -> Result<(), ApiError> {
    json::expect_empty(resp).await
}

/// Builds an `application/x-ndjson` streaming response.
#[must_use = "the response must be sent to the caller"]
pub fn ndjson_response(rx: mpsc::Receiver<Bytes>) -> Response<Body> {
    ndjson::response(rx)
}

/// Decodes a successful NDJSON response or a bounded JSON error response.
///
/// # Errors
///
/// Returns an internal error when a successful response is not
/// `application/x-ndjson`, or the decoded HTTP error for non-success statuses.
pub async fn expect_ndjson(response: Response<Incoming>) -> Result<JsonLines, ApiError> {
    ndjson::expect(response).await
}
