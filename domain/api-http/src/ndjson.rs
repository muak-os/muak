//! NDJSON response and streaming line decoding helpers.

use api::error::ApiError;
use http_body_util::BodyExt as _;
use hyper::Response;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use serde::de::DeserializeOwned;
use tokio::sync::mpsc;

use crate::body::Lines;

/// Incremental JSON-lines decoder over an HTTP/2 response body.
pub struct JsonLines {
    body: Incoming,
    buffer: Vec<u8>,
    line: u64,
    eof: bool,
}

impl JsonLines {
    const fn new(body: Incoming) -> Self {
        Self {
            body,
            buffer: Vec::new(),
            line: 0,
            eof: false,
        }
    }

    /// Decodes and returns the next JSON line, or `None` at end of stream.
    ///
    /// # Errors
    ///
    /// Returns an internal error when a line is not valid JSON for `T`, or an
    /// invalid request error when the response body cannot be read.
    pub async fn next<T: DeserializeOwned>(&mut self) -> Result<Option<T>, ApiError> {
        next_line(self).await
    }
}

/// Builds an `application/x-ndjson` streaming response.
#[must_use = "the response must be sent to the caller"]
pub(crate) fn response(rx: mpsc::Receiver<Bytes>) -> Response<crate::Body> {
    let mut response = Response::new(crate::Body::Lines(Lines::new(rx)));
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-ndjson"),
    );

    response
}

/// Decodes a successful NDJSON response or a bounded JSON error response.
///
/// # Errors
///
/// Returns an internal error when a successful response is not
/// `application/x-ndjson`, or the decoded HTTP error for non-success statuses.
pub(crate) async fn expect(response: Response<Incoming>) -> Result<JsonLines, ApiError> {
    if response.status().is_success() {
        if !is_ndjson_content_type(&response) {
            return Err(ApiError::internal("expected application/x-ndjson response"));
        }

        Ok(JsonLines::new(response.into_body()))
    } else {
        Err(crate::error::from_response(response).await)
    }
}

async fn next_line<T: DeserializeOwned>(lines: &mut JsonLines) -> Result<Option<T>, ApiError> {
    loop {
        match take_line(lines) {
            Some(line) if !line.is_empty() => return decode_line(lines.line, &line).map(Some),
            Some(_) => {}
            None if lines.eof => return finish_line(lines),
            None => fill_line(lines).await?,
        }
    }
}

fn take_line(lines: &mut JsonLines) -> Option<Vec<u8>> {
    let index = lines.buffer.iter().position(|byte| *byte == b'\n')?;
    let tail = lines.buffer.split_off(index.saturating_add(1));
    let mut line = core::mem::replace(&mut lines.buffer, tail);
    line.truncate(index);
    lines.line = lines.line.saturating_add(1);

    Some(line)
}

fn finish_line<T: DeserializeOwned>(lines: &mut JsonLines) -> Result<Option<T>, ApiError> {
    let line = core::mem::take(&mut lines.buffer);
    if line.is_empty() {
        return Ok(None);
    }
    lines.line = lines.line.saturating_add(1);

    decode_line(lines.line, &line).map(Some)
}

async fn fill_line(lines: &mut JsonLines) -> Result<(), ApiError> {
    match lines.body.frame().await {
        Some(Ok(frame)) => {
            if let Ok(data) = frame.into_data() {
                lines.buffer.extend_from_slice(&data);
            }
        }
        Some(Err(error)) => {
            return Err(ApiError::invalid_request(format!(
                "failed to read NDJSON stream: {error}"
            )));
        }
        None => lines.eof = true,
    }

    Ok(())
}

fn decode_line<T: DeserializeOwned>(line: u64, bytes: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(bytes)
        .map_err(|error| ApiError::internal(format!("invalid NDJSON line {line}: {error}")))
}

fn is_ndjson_content_type(response: &Response<Incoming>) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(is_ndjson_media_type)
}

fn is_ndjson_media_type(value: &str) -> bool {
    value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("application/x-ndjson")
}

#[cfg(test)]
mod tests {
    use hyper::StatusCode;

    use super::*;

    #[test]
    fn response_sets_ndjson_content_type_and_lines_body() {
        // ARRANGE
        let (tx, rx) = mpsc::channel(1);

        // ACT
        let response = response(rx);

        // ASSERT
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/x-ndjson")
        );
        assert!(matches!(response.body(), crate::Body::Lines(_)));
        drop(tx);
    }

    #[test]
    fn ndjson_media_type_accepts_parameters() {
        // ARRANGE
        let accepted = [
            "application/x-ndjson",
            "application/x-ndjson; charset=utf-8",
        ];
        let rejected = ["application/json", "text/plain", ""];

        // ACT
        let accepted_results = accepted.map(is_ndjson_media_type);
        let rejected_results = rejected.map(is_ndjson_media_type);

        // ASSERT
        assert!(accepted_results.into_iter().all(|value| value));
        assert!(rejected_results.into_iter().all(|value| !value));
    }
}
