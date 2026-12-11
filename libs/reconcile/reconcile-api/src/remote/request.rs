//! Request construction for the client.

use core::fmt::Write as _;
use std::io::ErrorKind;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Method, Request, Uri};
use serde::Serialize;

use super::ClientError;

const JSON: &str = "application/json";

pub(super) fn build(
    method: Method,
    path: &str,
    body: Vec<u8>,
) -> Result<Request<Full<Bytes>>, ClientError> {
    let mut request = Request::new(Full::new(Bytes::from(body)));
    *request.method_mut() = method;
    *request.uri_mut() = path.parse::<Uri>().map_err(|_error| invalid_path())?;
    request
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(JSON));

    Ok(request)
}

pub(super) fn request_json<B: Serialize>(
    method: Method,
    path: &str,
    body: &B,
) -> Result<Request<Full<Bytes>>, ClientError> {
    let body = serde_json::to_vec(body).map_err(ClientError::Json)?;

    build(method, path, body)
}

pub(super) fn path(segments: &[&str]) -> String {
    let mut path = String::new();

    for segment in segments {
        path.push('/');
        path.push_str(&encode_segment(segment));
    }

    path
}

fn encode_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());

    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            escape(&mut encoded, byte);
        }
    }

    encoded
}

// Appends the percent encoded form of `byte`.
fn escape(encoded: &mut String, byte: u8) {
    let _outcome = write!(encoded, "%{byte:02X}");
}

fn invalid_path() -> ClientError {
    ClientError::Io(std::io::Error::new(
        ErrorKind::InvalidInput,
        "invalid request path",
    ))
}
