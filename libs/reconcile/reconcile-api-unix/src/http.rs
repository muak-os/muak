//! Request body collection and response constructors for the transport.

use core::convert::Infallible;

use http_body_util::{BodyExt as _, Either, Full, StreamBody};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HeaderValue};
use hyper::{HeaderMap, Response, StatusCode};
use reconcile_api::errors::ApiError;
use serde_json::Value;
use tokio_stream::wrappers::ReceiverStream;

pub(crate) type WatchBody = StreamBody<ReceiverStream<Result<Frame<Bytes>, Infallible>>>;

pub(crate) type ResponseBody = Either<Full<Bytes>, WatchBody>;

pub(crate) async fn collect_body(
    mut body: Incoming,
    max_bytes: usize,
    declared: Option<u64>,
) -> Result<Vec<u8>, ApiError> {
    if declared.is_some_and(|length| length > u64::try_from(max_bytes).unwrap_or(u64::MAX)) {
        return Err(ApiError::RequestTooLarge);
    }
    let mut bytes = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_error| ApiError::BadRequest {
            message: String::from("failed to read request body"),
        })?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        if bytes.len().saturating_add(data.len()) > max_bytes {
            return Err(ApiError::RequestTooLarge);
        }
        bytes.extend_from_slice(&data);
    }

    Ok(bytes)
}

pub(crate) fn declared_length(headers: &HeaderMap) -> Option<u64> {
    let value = headers.get(CONTENT_LENGTH)?.to_str().ok()?;

    value.parse::<u64>().ok()
}

pub(crate) fn json_response(status: u16, value: &Value) -> Response<ResponseBody> {
    let body = Full::new(Bytes::from(value.to_string()));
    let mut response = Response::new(Either::Left(body));
    *response.status_mut() =
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    set_content_type(&mut response, "application/json");

    response
}

pub(crate) fn error_response(error: &ApiError) -> Response<ResponseBody> {
    json_response(error.status_code(), &error.to_json())
}

pub(crate) fn method_not_allowed() -> Response<ResponseBody> {
    let error = ApiError::BadRequest {
        message: String::from("method not allowed"),
    };

    json_response(405, &error.to_json())
}

pub(crate) fn ndjson_response(body: WatchBody) -> Response<ResponseBody> {
    let mut response = Response::new(Either::Right(body));
    *response.status_mut() = StatusCode::OK;
    set_content_type(&mut response, "application/x-ndjson");

    response
}

fn set_content_type(response: &mut Response<ResponseBody>, value: &'static str) {
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(value));
}
