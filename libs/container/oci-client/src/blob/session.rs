//! Chunked upload sessions of the distribution specification.

use hyper::body::Bytes;
use hyper::http::StatusCode;
use hyper::http::header::LOCATION;
use oci::reference::Image;

use super::CHUNK_SIZE;
use super::report::BlobProgress;
use crate::client::Client;
use crate::error::{ClientError, Result};
use crate::{endpoint, http};

pub(super) async fn start(client: &Client) -> Result<String> {
    let image = client.image();
    let url = format!(
        "{}://{}/v2/{}/blobs/uploads/",
        endpoint::scheme(image),
        image.registry,
        image.name
    );
    let response = http::post_any_status(client.http(), &url, client.authorization()).await?;
    if response.status() != StatusCode::ACCEPTED {
        return Err(ClientError::Push(format!(
            "blob upload start returned HTTP {} for {url}",
            response.status()
        )));
    }

    let location = response
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| {
            ClientError::Push(format!("blob upload start carried no Location for {url}"))
        })?;

    Ok(resolve_location(
        endpoint::scheme(image),
        &image.registry,
        location,
    ))
}

pub(super) async fn finish(
    client: &Client,
    location: &str,
    digest: &str,
    body: Bytes,
) -> Result<()> {
    let url = digest_url(location, digest);
    http::put(
        client.http(),
        &url,
        client.authorization(),
        "application/octet-stream",
        body,
    )
    .await?;

    Ok(())
}

pub(super) async fn chunks<B: BlobProgress>(
    client: &Client,
    location: &str,
    body: &Bytes,
    progress: &B,
) -> Result<String> {
    let mut location = location.to_owned();
    let mut offset = 0_usize;
    let total = u64::try_from(body.len()).unwrap_or(u64::MAX);

    while offset < body.len() {
        let end = offset.saturating_add(CHUNK_SIZE).min(body.len());
        location = patch_chunk(client, &location, offset, body.slice(offset..end)).await?;
        offset = end;
        progress.progress(u64::try_from(offset).unwrap_or(u64::MAX), total);
    }

    Ok(location)
}

/// Patch the buffered bytes into the upload session, starting it when needed.
pub(super) async fn flush(
    client: &Client,
    session: &mut Option<String>,
    offset: &mut usize,
    buffer: &mut Vec<u8>,
) -> Result<()> {
    let location = match session.take() {
        Some(location) => location,
        None => start(client).await?,
    };
    let length = buffer.len();
    let chunk = Bytes::from(core::mem::take(buffer));
    buffer.reserve(CHUNK_SIZE);
    *session = Some(patch_chunk(client, &location, *offset, chunk).await?);
    *offset = offset.saturating_add(length);

    Ok(())
}

async fn patch_chunk(
    client: &Client,
    location: &str,
    offset: usize,
    chunk: Bytes,
) -> Result<String> {
    let last = offset.saturating_add(chunk.len()).saturating_sub(1);
    let range = format!("{offset}-{last}");
    let response = http::patch(
        client.http(),
        location,
        client.authorization(),
        "application/octet-stream",
        &range,
        chunk.len(),
        chunk,
    )
    .await?;

    let (start, confirmed) = http::confirmed_range(&response)?;
    let expected_last = u64::try_from(last).unwrap_or(u64::MAX);
    if start != 0 || confirmed != expected_last {
        return Err(ClientError::Push(format!(
            "registry confirmed upload bytes {start}-{confirmed} but expected through byte {last} after {range}"
        )));
    }

    response_location(client.image(), &response, location)
}

fn response_location<B>(
    image: &Image,
    response: &hyper::Response<B>,
    previous: &str,
) -> Result<String> {
    let Some(value) = response.headers().get(LOCATION) else {
        return Ok(previous.to_owned());
    };
    let location = value.to_str().map_err(|error| {
        ClientError::Push(format!(
            "chunk upload Location header is not ASCII: {error}"
        ))
    })?;

    Ok(resolve_location(
        endpoint::scheme(image),
        &image.registry,
        location,
    ))
}

fn digest_url(location: &str, digest: &str) -> String {
    let separator = if location.contains('?') { '&' } else { '?' };

    format!("{location}{separator}digest={digest}")
}

fn resolve_location(scheme: &str, registry: &str, location: &str) -> String {
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.to_owned();
    }

    format!("{scheme}://{registry}/{}", location.trim_start_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_location_keeps_absolute_urls() {
        // ARRANGE
        let location = "https://other-host.example/v2/repo/blobs/uploads/u1";

        // ACT / ASSERT
        assert_eq!(
            resolve_location("https", "registry.example", location),
            location
        );
    }

    #[test]
    fn resolve_location_prefixes_absolute_and_relative_paths() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(
            resolve_location("http", "127.0.0.1:5000", "/v2/repo/blobs/uploads/u1"),
            "http://127.0.0.1:5000/v2/repo/blobs/uploads/u1"
        );
        assert_eq!(
            resolve_location("http", "127.0.0.1:5000", "v2/repo/blobs/uploads/u1"),
            "http://127.0.0.1:5000/v2/repo/blobs/uploads/u1"
        );
    }

    #[test]
    fn digest_url_appends_with_the_right_query_separator() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(
            digest_url(
                "https://r.example/v2/repo/blobs/uploads/u1?state=x",
                "sha256:abc"
            ),
            "https://r.example/v2/repo/blobs/uploads/u1?state=x&digest=sha256:abc"
        );
        assert_eq!(
            digest_url("https://r.example/v2/repo/blobs/uploads/u1", "sha256:abc"),
            "https://r.example/v2/repo/blobs/uploads/u1?digest=sha256:abc"
        );
    }

    #[test]
    fn response_location_absent_header_keeps_previous_location() {
        // ARRANGE
        let image = Image {
            registry: "127.0.0.1:5000".to_owned(),
            name: "repo".to_owned(),
            manifest_ref: "test".to_owned(),
        };
        let response = hyper::Response::builder()
            .status(StatusCode::ACCEPTED)
            .body(())
            .expect("build response");
        // ACT
        let result = response_location(&image, &response, "http://first");

        // ASSERT
        assert_eq!(result.expect("location"), "http://first");
    }

    #[test]
    fn response_location_relative_header_resolves_against_image() {
        // ARRANGE
        let image = Image {
            registry: "127.0.0.1:5000".to_owned(),
            name: "repo".to_owned(),
            manifest_ref: "test".to_owned(),
        };
        let response = hyper::Response::builder()
            .status(StatusCode::ACCEPTED)
            .header(LOCATION, "/v2/repo/blobs/uploads/u2")
            .body(())
            .expect("build response");
        // ACT
        let result = response_location(&image, &response, "http://first");

        // ASSERT
        assert_eq!(
            result.expect("location"),
            "http://127.0.0.1:5000/v2/repo/blobs/uploads/u2"
        );
    }

    #[test]
    fn response_location_absolute_header_replaces_previous_location() {
        // ARRANGE
        let image = Image {
            registry: "127.0.0.1:5000".to_owned(),
            name: "repo".to_owned(),
            manifest_ref: "test".to_owned(),
        };
        let response = hyper::Response::builder()
            .status(StatusCode::ACCEPTED)
            .header(LOCATION, "https://elsewhere/v2/repo/blobs/uploads/u3")
            .body(())
            .expect("build response");
        // ACT
        let result = response_location(&image, &response, "http://first");

        // ASSERT
        assert_eq!(
            result.expect("location"),
            "https://elsewhere/v2/repo/blobs/uploads/u3"
        );
    }

    #[test]
    fn response_location_non_ascii_header_is_an_error() {
        // ARRANGE
        let image = Image {
            registry: "127.0.0.1:5000".to_owned(),
            name: "repo".to_owned(),
            manifest_ref: "test".to_owned(),
        };
        let value = hyper::header::HeaderValue::from_bytes(b"/x/\xff").expect("header bytes");
        let response = hyper::Response::builder()
            .status(StatusCode::ACCEPTED)
            .header(LOCATION, value)
            .body(())
            .expect("build response");
        // ACT
        let result = response_location(&image, &response, "http://first");

        // ASSERT
        result.expect_err("non-ASCII location must fail");
    }
}
