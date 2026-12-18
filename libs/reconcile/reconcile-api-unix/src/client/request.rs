//! Request parsing helpers for the Unix socket client.

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{CONTENT_TYPE, HeaderMap, HeaderValue};
use hyper::{Method, Request, Uri};

pub(super) const JSON_CONTENT_TYPE: &str = "application/json";

pub(super) fn build_request(
    method: &str,
    path: &str,
    content_type: Option<&str>,
    body: Option<&[u8]>,
) -> std::io::Result<Request<Full<Bytes>>> {
    let method = parse_method(method)?;
    let uri = parse_uri(path)?;
    let header = if body.is_some() {
        content_type.map(content_type_header).transpose()?
    } else {
        None
    };
    let payload = body.map_or_else(Vec::new, <[u8]>::to_vec);
    let mut request = Request::new(Full::new(Bytes::from(payload)));
    *request.method_mut() = method;
    *request.uri_mut() = uri;
    if let Some(value) = header {
        request.headers_mut().insert(CONTENT_TYPE, value);
    }

    Ok(request)
}

fn content_type_header(content_type: &str) -> std::io::Result<HeaderValue> {
    if content_type == JSON_CONTENT_TYPE {
        return Ok(HeaderValue::from_static(JSON_CONTENT_TYPE));
    }

    HeaderValue::from_str(content_type)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))
}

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

pub(super) fn response_content_type(headers: &HeaderMap) -> Option<String> {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}
