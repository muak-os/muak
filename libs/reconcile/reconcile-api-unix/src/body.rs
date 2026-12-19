//! Request body collection with size limits and header extraction.

use http_body_util::BodyExt as _;
use hyper::body::Incoming;
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HeaderMap};
use reconcile_api::errors::ApiError;

use crate::query;

/// Rejects a declared content length above `max` before reading frames.
pub(crate) fn check_declared_length(headers: &HeaderMap, max: usize) -> Result<(), ApiError> {
    let Some(value) = headers.get(CONTENT_LENGTH) else {
        return Ok(());
    };
    let text = value
        .to_str()
        .map_err(|_error| bad(String::from("invalid content-length header")))?;
    let length = query::parse_u64(text)
        .ok_or_else(|| bad(format!("invalid content-length header: {text}")))?;
    let max = u64::try_from(max).unwrap_or(u64::MAX);
    if length > max {
        return Err(ApiError::RequestTooLarge);
    }

    Ok(())
}

/// Collects request body frames into `buffer`, rejecting sizes above `max`.
pub(crate) async fn collect(
    mut body: Incoming,
    max: usize,
    buffer: &mut Vec<u8>,
) -> Result<(), ApiError> {
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|error| bad(format!("failed to read request body: {error}")))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        let next = buffer
            .len()
            .checked_add(data.len())
            .ok_or(ApiError::RequestTooLarge)?;
        if next > max {
            return Err(ApiError::RequestTooLarge);
        }
        buffer.extend_from_slice(&data);
    }

    Ok(())
}

/// Extracts an optional UTF-8 content type header.
pub(crate) fn content_type(headers: &HeaderMap) -> Result<Option<&str>, ApiError> {
    let Some(value) = headers.get(CONTENT_TYPE) else {
        return Ok(None);
    };

    value
        .to_str()
        .map(Some)
        .map_err(|_error| bad(String::from("invalid content-type header")))
}

const fn bad(message: String) -> ApiError {
    ApiError::BadRequest { message }
}
