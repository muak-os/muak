//! NDJSON response and streaming line decoding helpers.

use api::error::ApiError;
use http_body_util::BodyExt as _;
use hyper::Response;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::mpsc;

use crate::body::{Body, Lines};
use crate::error;

/// Incremental JSON-lines decoder over an HTTP/2 response body.
pub struct JsonLines {
    body: Incoming,
    buffer: Vec<u8>,
    start: usize,
    line: u64,
    eof: bool,
}

enum LineOutcome<T> {
    Value(T),
    Error(ApiError),
    Skip,
    NeedMore,
}

impl JsonLines {
    const fn new(body: Incoming) -> Self {
        Self {
            body,
            buffer: Vec::new(),
            start: 0,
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
pub fn response(rx: mpsc::Receiver<Bytes>) -> Response<Body> {
    let mut response = Response::new(Body::Lines(Lines::new(rx)));
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-ndjson"),
    );

    response
}

/// Serializes a value as one compact JSON line terminated by a newline.
///
/// # Errors
///
/// Returns an internal error when the value cannot be serialized.
pub fn encode<T: Serialize>(value: &T) -> Result<Bytes, ApiError> {
    let mut bytes = serde_json::to_vec(value)
        .map_err(|error| ApiError::internal(format!("failed to serialize NDJSON line: {error}")))?;
    bytes.push(b'\n');

    Ok(Bytes::from(bytes))
}

/// Decodes a successful NDJSON response or a bounded JSON error response.
///
/// # Errors
///
/// Returns an internal error when a successful response is not
/// `application/x-ndjson`, or the decoded HTTP error for non-success statuses.
pub async fn expect(response: Response<Incoming>) -> Result<JsonLines, ApiError> {
    if response.status().is_success() {
        if !is_ndjson_content_type(&response) {
            return Err(ApiError::internal("expected application/x-ndjson response"));
        }

        Ok(JsonLines::new(response.into_body()))
    } else {
        Err(error::from_response(response).await)
    }
}

async fn next_line<T: DeserializeOwned>(lines: &mut JsonLines) -> Result<Option<T>, ApiError> {
    loop {
        match take_line::<T>(lines) {
            LineOutcome::Value(value) => return Ok(Some(value)),
            LineOutcome::Error(error) => return Err(error),
            LineOutcome::Skip => {}
            LineOutcome::NeedMore if lines.eof => return finish_line(lines),
            LineOutcome::NeedMore => fill_line(lines).await?,
        }
    }
}

fn take_line<T: DeserializeOwned>(lines: &mut JsonLines) -> LineOutcome<T> {
    let Some(index) = newline_offset(&lines.buffer, lines.start) else {
        return LineOutcome::NeedMore;
    };
    let end = lines.start.saturating_add(index);
    lines.line = lines.line.saturating_add(1);
    let line = lines.buffer.get(lines.start..end).unwrap_or_default();
    let result = if line.is_empty() {
        None
    } else {
        Some(decode_line(lines.line, line))
    };
    lines.start = end.saturating_add(1);
    compact(lines);
    match result {
        Some(Ok(value)) => LineOutcome::Value(value),
        Some(Err(error)) => LineOutcome::Error(error),
        None => LineOutcome::Skip,
    }
}

fn newline_offset(buffer: &[u8], start: usize) -> Option<usize> {
    buffer.get(start..)?.iter().position(|byte| *byte == b'\n')
}

fn finish_line<T: DeserializeOwned>(lines: &mut JsonLines) -> Result<Option<T>, ApiError> {
    let pending = lines.buffer.get(lines.start..).unwrap_or_default();
    if pending.is_empty() {
        return Ok(None);
    }
    let line_number = lines.line.saturating_add(1);
    let result = decode_line(line_number, pending);
    lines.line = line_number;
    lines.start = lines.buffer.len();
    compact(lines);
    result.map(Some)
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

fn compact(lines: &mut JsonLines) {
    if lines.start == 0 || lines.start < lines.buffer.len().saturating_sub(lines.start) {
        return;
    }
    let start = lines.start;
    lines.buffer.drain(..start);
    lines.start = 0;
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
    use serde_json::json;

    use super::*;

    #[test]
    fn encode_appends_newline_to_compact_json() {
        // ARRANGE
        let value = json!({"value": 42_i32});

        // ACT
        let encoded = encode(&value).unwrap();

        // ASSERT
        assert_eq!(encoded.as_ref(), b"{\"value\":42}\n");
    }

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
        assert!(matches!(response.body(), Body::Lines(_)));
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
