//! Bounded request body buffering for raw uploads.

use core::fmt::Display;

use api::error::ApiError;
use http_body::Body as HttpBody;
use http_body_util::BodyExt as _;
use hyper::body::{Bytes, Incoming};

/// Buffers a request body up to the given byte limit.
///
/// # Errors
///
/// Returns `RequestTooLarge` when the body exceeds `limit`, and
/// `InvalidRequest` when the body stream fails to read.
pub async fn read_body(body: Incoming, limit: u64) -> Result<Vec<u8>, ApiError> {
    collect(body, limit).await
}

async fn collect<B>(mut body: B, limit: u64) -> Result<Vec<u8>, ApiError>
where
    B: HttpBody<Data = Bytes> + Unpin,
    B::Error: Display,
{
    let mut bytes = Vec::new();
    let mut total = 0_u64;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|error| {
            ApiError::invalid_request(format!("failed to read request body: {error}"))
        })?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        let length = u64::try_from(data.len()).unwrap_or(u64::MAX);
        total = total.saturating_add(length);
        if total > limit {
            return Err(ApiError::request_too_large(format!(
                "request body exceeds limit of {limit} bytes"
            )));
        }
        bytes.extend_from_slice(data.as_ref());
    }

    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use core::pin::Pin;
    use core::task::{Context, Poll};
    use std::io::Error;

    use api::error::Code;
    use http_body::Frame;
    use http_body_util::Full;

    use super::*;

    struct FailingBody {
        first: Option<Bytes>,
    }

    impl HttpBody for FailingBody {
        type Data = Bytes;
        type Error = Error;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
            match self.first.take() {
                Some(bytes) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
                None => Poll::Ready(Some(Err(Error::other("boom")))),
            }
        }
    }

    #[tokio::test]
    async fn collect_returns_complete_body() {
        // ARRANGE
        let body = Full::new(Bytes::from_static(b"complete"));

        // ACT
        let bytes = collect(body, 32).await.unwrap();

        // ASSERT
        assert_eq!(bytes, b"complete");
    }

    #[tokio::test]
    async fn collect_rejects_body_over_limit_without_partial_result() {
        // ARRANGE
        let body = Full::new(Bytes::from_static(b"12345"));

        // ACT
        let error = collect(body, 4).await.unwrap_err();

        // ASSERT
        assert_eq!(error.code(), Code::RequestTooLarge);
        assert_eq!(error.code().http_status(), 413);
    }

    #[tokio::test]
    async fn collect_returns_read_error_and_discards_partial_bytes() {
        // ARRANGE
        let body = FailingBody {
            first: Some(Bytes::from_static(b"partial")),
        };

        // ACT
        let error = collect(body, 32).await.unwrap_err();

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert_eq!(error.code().http_status(), 400);
        assert!(error.message().contains("failed to read request body"));
    }
}
