//! HTTP request builders for registry operations.

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::http::request::Builder;
use hyper::{Method, Request};

use crate::error::{ClientError, Result};
use crate::http::Range;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.3";

pub(crate) fn get(
    url: &str,
    authorization: Option<&str>,
    accept_headers: &[&str],
    range: Option<&Range>,
) -> Result<Request<Full<Bytes>>> {
    let mut builder = base(Method::GET, url);
    for accept in accept_headers {
        builder = builder.header("Accept", *accept);
    }
    if let Some(range) = range {
        builder = builder.header(hyper::header::RANGE, range.header_value());
    }

    finish(url, builder, authorization, Full::new(Bytes::new()))
}

pub(crate) fn head(
    url: &str,
    authorization: Option<&str>,
    accept_headers: &[&str],
) -> Result<Request<Full<Bytes>>> {
    let mut builder = base(Method::HEAD, url);
    for accept in accept_headers {
        builder = builder.header("Accept", *accept);
    }

    finish(url, builder, authorization, Full::new(Bytes::new()))
}

pub(crate) fn post(url: &str, authorization: Option<&str>) -> Result<Request<Full<Bytes>>> {
    finish(
        url,
        base(Method::POST, url),
        authorization,
        Full::new(Bytes::new()),
    )
}

pub(crate) fn put(
    url: &str,
    authorization: Option<&str>,
    content_type: &str,
    body: Bytes,
) -> Result<Request<Full<Bytes>>> {
    let builder = base(Method::PUT, url).header("Content-Type", content_type);

    finish(url, builder, authorization, Full::new(body))
}

pub(crate) fn patch(
    url: &str,
    authorization: Option<&str>,
    content_type: &str,
    content_range: &str,
    content_length: usize,
    body: Bytes,
) -> Result<Request<Full<Bytes>>> {
    let builder = base(Method::PATCH, url)
        .header("Content-Type", content_type)
        .header("Content-Range", content_range)
        .header("Content-Length", content_length);

    finish(url, builder, authorization, Full::new(body))
}

fn base(method: Method, url: &str) -> Builder {
    Request::builder()
        .method(method)
        .uri(url)
        .header("User-Agent", USER_AGENT)
}

fn finish(
    url: &str,
    builder: Builder,
    authorization: Option<&str>,
    body: Full<Bytes>,
) -> Result<Request<Full<Bytes>>> {
    let builder = match authorization {
        Some(value) => builder.header("Authorization", value),
        None => builder,
    };

    builder
        .body(body)
        .map_err(|error| ClientError::network(url, "Failed to build request", &error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_requests_carry_accept_and_range_headers() {
        // ARRANGE
        let range = Range::from_start(2048);

        // ACT
        let request = get(
            "http://registry/v2/x",
            Some("token"),
            &["application/json"],
            Some(&range),
        )
        .expect("build request");

        // ASSERT
        assert_eq!(
            request
                .headers()
                .get("Accept")
                .map(|value| value.to_str().expect("utf8")),
            Some("application/json")
        );
        assert_eq!(
            request
                .headers()
                .get(hyper::header::RANGE)
                .map(|value| value.to_str().expect("utf8")),
            Some("bytes=2048-")
        );
        assert_eq!(
            request
                .headers()
                .get(hyper::header::AUTHORIZATION)
                .map(|value| value.to_str().expect("utf8")),
            Some("token")
        );
    }

    #[test]
    fn head_requests_carry_the_accept_headers() {
        // ARRANGE

        // ACT
        let request = head(
            "http://registry/v2/x/manifests/tag",
            Some("token"),
            &["application/json"],
        )
        .expect("build request");

        // ASSERT
        assert_eq!(
            request
                .headers()
                .get("Accept")
                .map(|value| value.to_str().expect("utf8")),
            Some("application/json")
        );
        assert_eq!(
            request
                .headers()
                .get(hyper::header::AUTHORIZATION)
                .map(|value| value.to_str().expect("utf8")),
            Some("token")
        );
    }

    #[test]
    fn put_requests_carry_the_content_type_and_body() {
        // ARRANGE
        let body = Bytes::from_static(b"payload");

        // ACT
        let request = put(
            "http://registry/v2/x",
            None,
            "application/octet-stream",
            body,
        )
        .expect("build request");

        // ASSERT
        assert_eq!(
            request
                .headers()
                .get("Content-Type")
                .map(|value| value.to_str().expect("utf8")),
            Some("application/octet-stream")
        );
    }

    #[test]
    fn finish_rejects_invalid_uris() {
        // ARRANGE

        // ACT
        let error = get("http://127.0.0.1:5000/has space", None, &[], None)
            .expect_err("request should fail");

        // ASSERT
        assert!(matches!(error, ClientError::Network(_)));
    }
}
