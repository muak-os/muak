//! Request parsing helpers for the Unix socket client.

use hyper::header::{CONTENT_TYPE, HeaderMap};
use hyper::{Method, Uri};

pub(super) const JSON_CONTENT_TYPE: &str = "application/json";

pub(super) fn parse_method(method: &str) -> std::io::Result<Method> {
    if method.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "HTTP method must not be empty",
        ));
    }

    Method::from_bytes(method.as_bytes())
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))
}

pub(super) fn parse_uri(path: &str) -> std::io::Result<Uri> {
    if path.is_empty() || !path.starts_with('/') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "request path must be non-empty and start with '/'",
        ));
    }

    format!("http://localhost{path}")
        .parse::<Uri>()
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))
}

pub(super) fn content_type(headers: &HeaderMap) -> Option<String> {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}
