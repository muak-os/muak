//! HTTP response construction for JSON envelopes and NDJSON streams.

use http_body_util::{Either, Full, StreamBody};
use hyper::body::{Bytes, Frame};
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::{Response, StatusCode};
use reconcile_api::errors::ApiError;
use serde_json::{Value, json};
use tokio::sync::mpsc::Receiver;
use tokio_stream::wrappers::ReceiverStream;

/// Response body supporting buffered JSON and streamed watch frames.
pub(crate) type Body =
    Either<Full<Bytes>, StreamBody<ReceiverStream<Result<Frame<Bytes>, std::io::Error>>>>;

/// One streaming body item.
pub(crate) type Item = Result<Frame<Bytes>, std::io::Error>;

/// Request rejection converted into an HTTP response.
pub(crate) enum Rejection {
    /// An API layer failure.
    Api(ApiError),
    /// A method not allowed by the resolved route.
    MethodNotAllowed,
}

impl Rejection {
    /// Builds the JSON response for this rejection.
    pub(crate) fn response(self) -> Response<Body> {
        match self {
            Self::Api(failure) => error(&failure),
            Self::MethodNotAllowed => method_not_allowed(),
        }
    }
}

impl From<ApiError> for Rejection {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

/// Builds a successful JSON response.
pub(crate) fn ok(value: &Value) -> Response<Body> {
    json_response(StatusCode::OK, value)
}

/// Builds an error response from an API error envelope.
pub(crate) fn error(error: &ApiError) -> Response<Body> {
    json_status(error.status_code(), &error.to_json())
}

/// Builds the method not allowed envelope with its transport status code.
pub(crate) fn method_not_allowed() -> Response<Body> {
    json_status(
        StatusCode::METHOD_NOT_ALLOWED.as_u16(),
        &json!({"reason": "BadRequest", "message": "method not allowed"}),
    )
}

/// Builds a streaming NDJSON response from a receiver.
pub(crate) fn stream(receiver: Receiver<Item>) -> Response<Body> {
    let mut response = Response::new(Either::Right(StreamBody::new(ReceiverStream::new(
        receiver,
    ))));
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-ndjson"),
    );

    response
}

fn json_response(status: StatusCode, value: &Value) -> Response<Body> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_error| {
        b"{\"reason\":\"Internal\",\"message\":\"internal error\"}".to_vec()
    });
    let mut response = Response::new(Either::Left(Full::new(Bytes::from(body))));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

    response
}

fn json_status(status_code: u16, value: &Value) -> Response<Body> {
    let status = StatusCode::from_u16(status_code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);

    json_response(status, value)
}
