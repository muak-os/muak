//! Bounded request body buffering for raw uploads.

use api::error::ApiError;
use hyper::body::Incoming;

use crate::bounded::{self, Policy};

/// Buffers a request body up to the given byte limit.
///
/// # Errors
///
/// Returns `RequestTooLarge` when the body exceeds `limit`, and
/// `InvalidRequest` when the body stream fails to read.
pub async fn read_body(body: Incoming, limit: u64) -> Result<Vec<u8>, ApiError> {
    bounded::read(body, limit, Policy::Reject).await
}
