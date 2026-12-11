//! Response bodies, JSON encoding and status mapping.

use core::convert::Infallible;

use http_body_util::combinators::BoxBody;
use http_body_util::{Empty, Full};
use hyper::body::Bytes;
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Response, StatusCode};
use serde::Serialize;

use crate::errors::ApiError;
use crate::wire::ApiErrorJson;

const JSON: &str = "application/json";

/// Response body used by every route.
pub(super) type Body = BoxBody<Bytes, Infallible>;

pub(super) fn json<T: Serialize>(
    status: StatusCode,
    value: &T,
) -> Result<Response<Body>, ApiError> {
    let bytes = serde_json::to_vec(value).map_err(|_error| ApiError::Internal)?;
    let mut response = Response::new(Body::new(Full::new(Bytes::from(bytes))));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(JSON));

    Ok(response)
}

pub(super) fn empty(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Body::new(Empty::<Bytes>::new()));
    *response.status_mut() = status;

    response
}

pub(super) fn error(error: ApiError) -> Response<Body> {
    let body = serde_json::to_vec(&ApiErrorJson::from(error)).unwrap_or_default();
    let mut response = Response::new(Body::new(Full::new(Bytes::from(body))));
    *response.status_mut() = status_code(error);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(JSON));

    response
}

pub(super) const fn status_code(error: ApiError) -> StatusCode {
    match error {
        ApiError::Conflict => StatusCode::CONFLICT,
        ApiError::Forbidden => StatusCode::FORBIDDEN,
        ApiError::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        ApiError::Invalid { .. } => StatusCode::BAD_REQUEST,
        ApiError::NotFound => StatusCode::NOT_FOUND,
    }
}
