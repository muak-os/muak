//! Registry blob operations per the distribution specification.

pub mod report;
mod session;

use hyper::body::Bytes;
use hyper::http::StatusCode;
use oci::digest::Verifier;
use oci::reference::Image;
use report::BlobProgress;
use session::{chunks, finish, flush, start};

use crate::client::Client;
use crate::error::{ClientError, Result};
use crate::{endpoint, http};

/// Size below which the blob still travels in one request.
const SMALL_LIMIT: usize = 4 * 1024 * 1024;

/// Maximum PATCH chunk size, and the streaming upload buffer limit once a session is open.
const CHUNK_SIZE: usize = 2 * 1024 * 1024;

/// Build the blob URL for a given image reference and digest.
#[must_use = "callers need the URL to request the blob"]
pub fn build_url(image: &Image, digest: &str) -> String {
    format!(
        "{}://{}/v2/{}/blobs/{}",
        endpoint::scheme(image),
        image.registry,
        image.name,
        digest
    )
}

/// Check whether the registry already holds a blob.
///
/// # Errors
///
/// Returns an error when the HEAD request fails or answers an unexpected status.
pub async fn exists(client: &Client, digest: &str) -> Result<bool> {
    let url = build_url(client.image(), digest);
    let response = http::head_any_status(client.http(), &url, client.authorization()).await?;

    match response.status() {
        StatusCode::OK => Ok(true),
        StatusCode::NOT_FOUND => Ok(false),
        status => Err(ClientError::Push(format!(
            "blob HEAD returned HTTP {status} for {url}"
        ))),
    }
}

/// Upload a blob via the POST-then-PUT dance of the distribution spec.
///
/// # Errors
///
/// Returns an error when the upload session cannot start, a chunk transfer
/// fails or is dropped by the registry, or the final PUT fails.
pub async fn upload<B: BlobProgress, Body: Into<Bytes>>(
    client: &Client,
    digest: &str,
    body: Body,
    progress: &B,
) -> Result<()> {
    let body = body.into();
    let total = u64::try_from(body.len()).unwrap_or(u64::MAX);
    progress.started(digest, total);
    if body.len() <= SMALL_LIMIT {
        let location = start(client).await?;
        finish(client, &location, digest, body).await?;
        progress.progress(total, total);
        progress.finished(digest);

        return Ok(());
    }

    let location = start(client).await?;
    let location = chunks(client, &location, &body, progress).await?;

    finish(client, &location, digest, Bytes::new()).await?;
    progress.finished(digest);

    Ok(())
}

/// Stream a blob from `source` to `destination`, buffering at most `SMALL_LIMIT` bytes.
///
/// # Errors
///
/// Returns an error when the source cannot be read, a chunk transfer fails, or the
/// bytes do not match `digest`.
pub async fn transfer<B: BlobProgress>(
    source: &Client,
    destination: &Client,
    digest: &str,
    size: u64,
    progress: &B,
) -> Result<()> {
    progress.started(digest, size);
    let url = build_url(source.image(), digest);
    let response = http::get(source.http(), &url, source.authorization(), &[]).await?;
    let mut verifier = Verifier::new(digest)
        .map_err(|error| ClientError::Push(format!("blob {digest} cannot be verified: {error}")))?;
    let mut body = response.into_body();
    let mut buffer = Vec::new();
    let mut session: Option<String> = None;
    let mut offset = 0_usize;
    let mut sent = 0_u64;

    while let Some(frame) = http::body_frame(&url, &mut body).await? {
        verifier.update(&frame);
        sent = sent.saturating_add(u64::try_from(frame.len()).unwrap_or(u64::MAX));
        let flushed = push(destination, &mut session, &mut offset, &mut buffer, &frame).await?;
        if flushed {
            progress.progress(sent, size);
        }
    }

    if session.is_some() && !buffer.is_empty() {
        flush(destination, &mut session, &mut offset, &mut buffer).await?;
    }
    let location = match session {
        Some(location) => location,
        None => start(destination).await?,
    };
    verifier.verify().map_err(|error| {
        ClientError::Push(format!(
            "blob {digest} does not match the source bytes: {error}"
        ))
    })?;
    finish(destination, &location, digest, Bytes::from(buffer)).await?;
    progress.progress(sent, size);
    progress.finished(digest);

    Ok(())
}

async fn push(
    client: &Client,
    session: &mut Option<String>,
    offset: &mut usize,
    buffer: &mut Vec<u8>,
    data: &[u8],
) -> Result<bool> {
    let mut rest = data;
    let mut flushed = false;

    while !rest.is_empty() {
        let limit = if session.is_some() {
            CHUNK_SIZE
        } else {
            SMALL_LIMIT
        };
        if buffer.len() == limit {
            flush(client, session, offset, buffer).await?;
            flushed = true;
            continue;
        }
        let room = limit.saturating_sub(buffer.len());
        let (piece, tail) = rest.split_at(room.min(rest.len()));
        buffer.extend_from_slice(piece);
        rest = tail;
    }

    Ok(flushed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_url_uses_registry_scheme_and_digest() {
        // ARRANGE
        let image = Image {
            registry: "127.0.0.1:5000".to_owned(),
            name: "repo/name".to_owned(),
            manifest_ref: "test".to_owned(),
        };

        // ACT / ASSERT
        assert_eq!(
            build_url(&image, "sha256:abc"),
            "http://127.0.0.1:5000/v2/repo/name/blobs/sha256:abc"
        );
    }

    #[tokio::test]
    async fn push_accumulates_frames_without_reserving_the_small_limit() {
        // ARRANGE
        let client = Client::local("registry.example/repo:tag").expect("build offline client");
        let frame = [0_u8; 512];
        let mut session = None;
        let mut offset = 0;
        let mut buffer = Vec::new();

        // ACT
        let flushed = push(&client, &mut session, &mut offset, &mut buffer, &frame)
            .await
            .expect("buffer one frame");

        // ASSERT
        assert!(!flushed);
        assert_eq!(buffer.len(), frame.len());
        assert!(
            buffer.capacity() < SMALL_LIMIT,
            "the upload buffer must grow with the incoming data, not reserve the small-blob limit"
        );
    }
}
