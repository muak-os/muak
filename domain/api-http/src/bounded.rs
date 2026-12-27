//! Bounded body collection shared by upload and error decoding paths.

use core::fmt::Display;

use api::error::ApiError;
use http_body::Body as HttpBody;
use http_body_util::BodyExt as _;
use hyper::body::Bytes;

/// Controls how bounded collection handles excess size and read failures.
#[derive(Clone, Copy)]
pub(crate) enum Policy {
    /// Stops at the limit and ignores read failures.
    Truncate,
    /// Rejects bodies over the limit and propagates read failures.
    Reject,
}

/// Reads a body up to `limit` bytes according to `policy`.
pub(crate) async fn read<B>(mut body: B, limit: u64, policy: Policy) -> Result<Vec<u8>, ApiError>
where
    B: HttpBody<Data = Bytes> + Unpin,
    B::Error: Display,
{
    let mut bytes = Vec::new();
    let mut total = 0_u64;
    loop {
        if matches!(policy, Policy::Truncate) && total >= limit {
            break;
        }
        let Some(frame) = body.frame().await else {
            break;
        };
        let frame = match frame {
            Ok(frame) => frame,
            Err(_) if matches!(policy, Policy::Truncate) => break,
            Err(error) => {
                return Err(ApiError::invalid_request(format!(
                    "failed to read request body: {error}"
                )));
            }
        };
        let Ok(data) = frame.into_data() else {
            continue;
        };
        let length = u64::try_from(data.len()).unwrap_or(u64::MAX);
        if matches!(policy, Policy::Reject) && total.saturating_add(length) > limit {
            return Err(ApiError::request_too_large(format!(
                "request body exceeds limit of {limit} bytes"
            )));
        }
        let take = match policy {
            Policy::Truncate => {
                usize::try_from(length.min(limit.saturating_sub(total))).unwrap_or(usize::MAX)
            }
            Policy::Reject => data.len(),
        };
        let chunk = data.get(..take).unwrap_or_default();
        bytes.extend_from_slice(chunk);
        total = total.saturating_add(u64::try_from(take).unwrap_or(u64::MAX));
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
    async fn reject_returns_complete_body() {
        // ARRANGE
        let body = Full::new(Bytes::from_static(b"complete"));

        // ACT
        let bytes = read(body, 32, Policy::Reject).await.unwrap();

        // ASSERT
        assert_eq!(bytes, b"complete");
    }

    #[tokio::test]
    async fn reject_rejects_body_over_limit_without_partial_result() {
        // ARRANGE
        let body = Full::new(Bytes::from_static(b"12345"));

        // ACT
        let error = read(body, 4, Policy::Reject).await.unwrap_err();

        // ASSERT
        assert_eq!(error.code(), Code::RequestTooLarge);
        assert_eq!(error.code().http_status(), 413);
    }

    #[tokio::test]
    async fn reject_returns_read_error_and_discards_partial_bytes() {
        // ARRANGE
        let body = FailingBody {
            first: Some(Bytes::from_static(b"partial")),
        };

        // ACT
        let error = read(body, 32, Policy::Reject).await.unwrap_err();

        // ASSERT
        assert_eq!(error.code(), Code::InvalidRequest);
        assert_eq!(error.code().http_status(), 400);
        assert!(error.message().contains("failed to read request body"));
    }

    #[tokio::test]
    async fn truncate_returns_prefix_up_to_limit() {
        // ARRANGE
        let body = Full::new(Bytes::from_static(b"12345"));

        // ACT
        let bytes = read(body, 4, Policy::Truncate).await.unwrap();

        // ASSERT
        assert_eq!(bytes, b"1234");
    }

    #[tokio::test]
    async fn truncate_ignores_read_errors_and_keeps_partial_bytes() {
        // ARRANGE
        let body = FailingBody {
            first: Some(Bytes::from_static(b"partial")),
        };

        // ACT
        let bytes = read(body, 32, Policy::Truncate).await.unwrap();

        // ASSERT
        assert_eq!(bytes, b"partial");
    }
}
