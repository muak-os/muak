//! Concrete request and response bodies.

use core::pin::Pin;
use core::task::{Context, Poll};

use api::error::ApiError;
use http_body::{Body as HttpBody, Frame, SizeHint};
use hyper::body::{Bytes, Incoming};
use tokio::io::ReadBuf;
use tokio::sync::mpsc::Receiver;

const FILE_CHUNK_SIZE: usize = 64 * 1024;

/// Concrete body used by HTTP/2 JSON requests and responses.
pub enum Body {
    /// Body with no frames.
    Empty,
    /// Body backed by a single in-memory chunk.
    Full(Bytes),
    /// Body received from an HTTP/2 stream.
    Incoming(Incoming),
    /// Body streamed from a line channel.
    Lines(Lines),
    /// Body streamed from a file.
    File(File),
}

impl HttpBody for Body {
    type Data = Bytes;
    type Error = ApiError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match *self.get_mut() {
            Self::Empty => Poll::Ready(None),
            Self::Full(ref mut bytes) => poll_full(bytes),
            Self::Incoming(ref mut incoming) => poll_incoming(incoming, cx),
            Self::Lines(ref mut lines) => Pin::new(lines).poll_frame(cx),
            Self::File(ref mut file) => Pin::new(file).poll_frame(cx),
        }
    }

    fn is_end_stream(&self) -> bool {
        match *self {
            Self::Empty => true,
            Self::Full(ref bytes) => bytes.is_empty(),
            Self::Incoming(ref incoming) => incoming.is_end_stream(),
            Self::Lines(ref lines) => lines.is_end_stream(),
            Self::File(ref file) => file.is_end_stream(),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match *self {
            Self::Empty => SizeHint::with_exact(0),
            Self::Full(ref bytes) => {
                SizeHint::with_exact(u64::try_from(bytes.len()).unwrap_or(u64::MAX))
            }
            Self::Incoming(ref incoming) => incoming.size_hint(),
            Self::Lines(ref lines) => lines.size_hint(),
            Self::File(ref file) => file.size_hint(),
        }
    }
}

/// Streaming body backed by a bounded channel of line chunks.
pub struct Lines {
    rx: Receiver<Bytes>,
}

impl Lines {
    /// Creates a streaming body from the receiving half of a line channel.
    #[must_use = "the response body must own the receiver"]
    pub const fn new(rx: Receiver<Bytes>) -> Self {
        Self { rx }
    }
}

impl HttpBody for Lines {
    type Data = Bytes;
    type Error = ApiError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.get_mut().rx.poll_recv(cx) {
            Poll::Ready(Some(bytes)) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }

    fn is_end_stream(&self) -> bool {
        false
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::default()
    }
}

/// Streaming body backed by a file read in bounded chunks.
pub struct File {
    source: tokio::fs::File,
    buffer: Vec<u8>,
    done: bool,
}

impl File {
    /// Opens a file for streaming as a request body.
    ///
    /// # Errors
    ///
    /// Returns an internal error when the file cannot be opened.
    pub fn open(path: &std::path::Path) -> Result<Self, ApiError> {
        let std_file = std::fs::File::open(path)
            .map_err(|error| ApiError::internal(format!("failed to open upload file: {error}")))?;

        Ok(Self {
            source: tokio::fs::File::from_std(std_file),
            buffer: vec![0_u8; FILE_CHUNK_SIZE],
            done: false,
        })
    }
}

impl HttpBody for File {
    type Data = Bytes;
    type Error = ApiError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let this = self.get_mut();
        if this.done {
            return Poll::Ready(None);
        }

        let (poll, length) = {
            let mut read_buf = ReadBuf::new(&mut this.buffer);
            let poll =
                tokio::io::AsyncRead::poll_read(Pin::new(&mut this.source), cx, &mut read_buf);

            (poll, read_buf.filled().len())
        };
        let length = match poll {
            Poll::Ready(Ok(())) => length,
            Poll::Ready(Err(error)) => {
                this.done = true;

                return Poll::Ready(Some(Err(ApiError::internal(format!(
                    "failed to read upload file: {error}"
                )))));
            }
            Poll::Pending => return Poll::Pending,
        };
        if length == 0 {
            this.done = true;

            return Poll::Ready(None);
        }
        let bytes = this
            .buffer
            .get(..length)
            .map_or_else(Bytes::new, Bytes::copy_from_slice);

        Poll::Ready(Some(Ok(Frame::data(bytes))))
    }

    fn is_end_stream(&self) -> bool {
        self.done
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::default()
    }
}

fn poll_full(bytes: &mut Bytes) -> Poll<Option<Result<Frame<Bytes>, ApiError>>> {
    if bytes.is_empty() {
        return Poll::Ready(None);
    }

    Poll::Ready(Some(Ok(Frame::data(core::mem::take(bytes)))))
}

fn poll_incoming(
    incoming: &mut Incoming,
    cx: &mut Context<'_>,
) -> Poll<Option<Result<Frame<Bytes>, ApiError>>> {
    match Pin::new(incoming).poll_frame(cx) {
        Poll::Ready(Some(Ok(frame))) => Poll::Ready(Some(Ok(frame))),
        Poll::Ready(Some(Err(error))) => Poll::Ready(Some(Err(incoming_error(&error)))),
        Poll::Ready(None) => Poll::Ready(None),
        Poll::Pending => Poll::Pending,
    }
}

fn incoming_error(error: &hyper::Error) -> ApiError {
    ApiError::invalid_request(format!("request body read failed: {error}"))
}

#[cfg(test)]
mod tests {
    use http_body_util::BodyExt as _;
    use tokio::sync::mpsc;

    use super::*;

    #[tokio::test]
    async fn empty_body_ends_without_frames() {
        // ARRANGE
        let mut body = Body::Empty;

        // ACT
        let frame = body.frame().await;

        // ASSERT
        assert!(frame.is_none());
        assert!(body.is_end_stream());
        assert_eq!(body.size_hint().exact(), Some(0));
    }

    #[tokio::test]
    async fn full_body_yields_one_frame() {
        // ARRANGE
        let mut body = Body::Full(Bytes::from_static(b"payload"));

        // ACT
        let frame = body.frame().await;

        // ASSERT
        assert_eq!(
            frame.unwrap().unwrap().into_data().unwrap(),
            Bytes::from_static(b"payload")
        );
        assert!(body.frame().await.is_none());
        assert!(body.is_end_stream());
        assert_eq!(body.size_hint().exact(), Some(0));
    }

    #[tokio::test]
    async fn lines_body_ends_when_channel_closes() {
        // ARRANGE
        let (tx, rx) = mpsc::channel(2);
        let mut body = Lines::new(rx);
        tx.send(Bytes::from_static(b"line\n")).await.unwrap();

        // ACT
        let frame = body.frame().await;
        drop(tx);
        let end = body.frame().await;

        // ASSERT
        assert_eq!(
            frame.unwrap().unwrap().into_data().unwrap(),
            Bytes::from_static(b"line\n")
        );
        assert!(end.is_none());
    }
}
