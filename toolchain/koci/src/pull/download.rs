//! OCI layer blob downloading, decompression, and cached-content access.

use std::fs::File;
use std::io::Read;

use flate2::read::MultiGzDecoder;
use oci::digest::Verifier;
use oci::media::{
    DOCKER_LAYER_GZIP_MEDIA_TYPE, DOCKER_LAYER_MEDIA_TYPE, OCI_LAYER_GZIP_MEDIA_TYPE,
    OCI_LAYER_MEDIA_TYPE,
};
use oci::reference::Image;
use oci_client::auth::Access;
use oci_client::blob::build_url;
use oci_client::client::Client;
use oci_client::error::ClientError;
use oci_client::http::{Range, get, get_range, is_partial, stream_body_to_sink};
use oci_client::transport::Transport;
use tokio::sync::mpsc::UnboundedSender;
use tui::progress::sink::{Sink, Tracker};

use super::Strategy;
use super::content::{Content, Ingest};
use crate::error::{KociError, Result};
use crate::progress::{ByteSample, Phase};

/// HTTP status code for a staging prefix that overshoots the blob.
const RANGE_NOT_SATISFIABLE: u16 = 416;

/// Where a layer blob's bytes come from.
#[derive(Debug)]
pub enum BlobSource<'bytes> {
    /// A blob streamed from a committed store file.
    File(File),
    /// A blob borrowed from memory.
    Borrowed(&'bytes [u8]),
}

impl Read for BlobSource<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match *self {
            Self::File(ref mut file) => file.read(buf),
            Self::Borrowed(ref mut bytes) => bytes.read(buf),
        }
    }
}

/// A sequential streaming reader for one layer blob.
#[derive(Debug)]
pub enum LayerReader<'bytes> {
    /// A plain (uncompressed) layer.
    Plain(BlobSource<'bytes>),
    /// A gzip layer decoded on the fly, members concatenated.
    Gzipped(MultiGzDecoder<BlobSource<'bytes>>),
}

impl Read for LayerReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match *self {
            Self::Plain(ref mut source) => source.read(buf),
            Self::Gzipped(ref mut decoder) => decoder.read(buf),
        }
    }
}

/// Byte samples for one layer blob, sent to the pull scheduler.
#[derive(Clone, Debug)]
pub(crate) struct ByteProgress {
    sender: UnboundedSender<ByteSample>,
    index: usize,
    total: u64,
}

impl ByteProgress {
    /// Sends samples for layer `index`, declared as `total` bytes.
    pub(crate) const fn new(sender: UnboundedSender<ByteSample>, index: usize, total: u64) -> Self {
        Self {
            sender,
            index,
            total,
        }
    }
}

impl Tracker for ByteProgress {
    fn advance(&self, current: u64) {
        let _send_result = self.sender.send(ByteSample {
            phase: Phase::Download,
            index: Some(self.index),
            current,
            total: self.total,
        });
    }
}

/// How a layer blob is compressed, derived from its media type.
enum Codec {
    Gzip,
    Plain,
}

fn codec(media_type: Option<&str>) -> Result<Codec> {
    match media_type {
        Some(OCI_LAYER_GZIP_MEDIA_TYPE | DOCKER_LAYER_GZIP_MEDIA_TYPE) => Ok(Codec::Gzip),
        Some(OCI_LAYER_MEDIA_TYPE | DOCKER_LAYER_MEDIA_TYPE) | None => Ok(Codec::Plain),
        Some(other) => Err(KociError::UnsupportedLayerMediaType(other.to_owned())),
    }
}

/// Wrap a blob source in the appropriate streaming decompressor.
///
/// # Errors
///
/// Returns an error when the layer media type is not supported.
pub(crate) fn decompress<'bytes>(
    source: BlobSource<'bytes>,
    media_type: Option<&str>,
) -> Result<LayerReader<'bytes>> {
    match codec(media_type)? {
        Codec::Gzip => Ok(LayerReader::Gzipped(MultiGzDecoder::new(source))),
        Codec::Plain => Ok(LayerReader::Plain(source)),
    }
}

/// Download a blob from the registry into memory, verifying its digest.
///
/// # Errors
///
/// Returns an error when the download fails or the digest does not match.
pub(crate) async fn blob(
    http: &Transport,
    image_ref: &Image,
    digest: &str,
    authorization: Option<&str>,
    progress: Option<ByteProgress>,
) -> Result<Vec<u8>> {
    let url = build_url(image_ref, digest);

    let resp = get(http, &url, authorization, &[]).await?;
    let mut digest_verifier = Verifier::new(digest)?;

    let mut bytes = Vec::new();
    let mut sink = Sink::new(&mut bytes, progress, 0);
    stream_body_to_sink(resp, &url, &mut sink, &mut digest_verifier).await?;
    digest_verifier.verify()?;

    Ok(bytes)
}

/// Stream a blob into the content store, verifying its digest on commit.
///
/// # Errors
///
/// Returns an error when the download fails, the digest does not match, or
/// the store ingest fails.
pub(crate) async fn fetch_into_store(
    content: &Content,
    client: &Client,
    digest: &str,
    progress: Option<ByteProgress>,
    strategy: Strategy,
) -> Result<u64> {
    if let Some(size) = content.has_blob(digest) {
        return Ok(size);
    }
    if strategy == Strategy::CacheOnly {
        return Err(KociError::Offline {
            missing: format!("blob {digest}"),
        });
    }

    let client = if client.authorization().is_none() {
        client.authenticate(Access::Pull).await?
    } else {
        client.clone()
    };
    let mut ingest = content.blob_writer(digest)?;
    let url = build_url(client.image(), digest);
    let verifier = stream_blob(
        &mut ingest,
        client.http(),
        &url,
        digest,
        client.authorization(),
        progress,
    )
    .await?;

    ingest.commit(verifier)
}

/// Stream the blob body into `ingest`, resuming staged bytes via Range.
async fn stream_blob(
    ingest: &mut Ingest,
    http: &Transport,
    url: &str,
    digest: &str,
    authorization: Option<&str>,
    progress: Option<ByteProgress>,
) -> Result<Verifier> {
    let offset = ingest.resume_offset();
    if offset > 0 {
        let range = Range::from_start(offset);
        return match get_range(http, url, authorization, &[], &range).await {
            Ok(resp) if is_partial(&resp) => {
                let mut digest_verifier = Verifier::new(digest)?;
                ingest.hash_prefix(&mut digest_verifier)?;
                let mut sink = Sink::new(ingest, progress, offset);
                stream_body_to_sink(resp, url, &mut sink, &mut digest_verifier).await?;

                Ok(digest_verifier)
            }
            Ok(resp) => {
                // The registry ignored the Range header, we fetch the whole blob.
                ingest.restart()?;
                let mut digest_verifier = Verifier::new(digest)?;
                let mut sink = Sink::new(ingest, progress, 0);
                stream_body_to_sink(resp, url, &mut sink, &mut digest_verifier).await?;

                Ok(digest_verifier)
            }
            Err(ClientError::Status {
                status: RANGE_NOT_SATISFIABLE,
                ..
            }) => {
                // The staged prefix overshoots the blob, we start over.
                ingest.restart()?;
                let resp = get(http, url, authorization, &[]).await?;
                let mut digest_verifier = Verifier::new(digest)?;
                let mut sink = Sink::new(ingest, progress, 0);
                stream_body_to_sink(resp, url, &mut sink, &mut digest_verifier).await?;

                Ok(digest_verifier)
            }
            Err(error) => Err(KociError::Client(error)),
        };
    }
    let resp = get(http, url, authorization, &[]).await?;
    let mut digest_verifier = Verifier::new(digest)?;
    let mut sink = Sink::new(ingest, progress, 0);
    stream_body_to_sink(resp, url, &mut sink, &mut digest_verifier).await?;

    Ok(digest_verifier)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use oci_client::client::Client;
    use tempfile::TempDir;

    use super::*;

    const PLAIN_LAYER: &str = "application/vnd.oci.image.layer.v1.tar";

    fn test_store_bytes() -> (File, Vec<u8>) {
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("layer.tar");
        let mut file = File::create(&path).expect("create layer file");
        file.write_all(b"tar-entry-bytes").expect("write layer");
        let bytes = b"tar-entry-bytes".to_vec();

        (
            File::options().read(true).open(&path).expect("open layer"),
            bytes,
        )
    }

    #[test]
    fn decompress_file_streams_plain_blobs() {
        // ARRANGE
        let (file, bytes) = test_store_bytes();

        // ACT
        let mut reader = decompress(BlobSource::File(file), Some(PLAIN_LAYER)).expect("decompress");
        let mut got = Vec::new();
        reader.read_to_end(&mut got).expect("read");

        // ASSERT
        assert_eq!(got, bytes);
    }

    #[test]
    fn decompress_file_rejects_unsupported_media_types() {
        // ARRANGE
        let (file, _) = test_store_bytes();

        // ACT / ASSERT
        let error = decompress(BlobSource::File(file), Some("application/x-something"))
            .expect_err("unsupported");
        assert!(
            error.to_string().contains("application/x-something"),
            "the error must name the media type: {error}"
        );
    }

    #[test]
    fn decompress_streams_plain_and_gzip_bytes() {
        // ARRANGE
        let mut gzipped = Vec::new();
        let mut encoder = GzEncoder::new(&mut gzipped, Compression::default());
        encoder.write_all(b"uncompressed").expect("gzip write");
        encoder.finish().expect("gzip finish");

        // ACT / ASSERT
        let mut plain = decompress(BlobSource::Borrowed(b"uncompressed"), Some(PLAIN_LAYER))
            .expect("decompress");
        let mut got = Vec::new();
        plain.read_to_end(&mut got).expect("read");
        assert_eq!(got, b"uncompressed");

        let mut layer = decompress(
            BlobSource::Borrowed(&gzipped),
            Some("application/vnd.oci.image.layer.v1.tar+gzip"),
        )
        .expect("decompress");
        let mut got = Vec::new();
        layer.read_to_end(&mut got).expect("read");
        assert_eq!(got, b"uncompressed");
    }

    #[test]
    fn cache_only_reports_a_cold_blob_miss() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let content = Content::at(Some(tmp.path().to_path_buf()));
        let client = Client::local("127.0.0.1:1/repo:tag").expect("client should build");
        let digest = "sha256:0000";

        // ACT
        let error = crate::runtime::runtime()
            .expect("runtime")
            .block_on(fetch_into_store(
                &content,
                &client,
                digest,
                None,
                Strategy::CacheOnly,
            ))
            .expect_err("a cold blob must fail offline");

        // ASSERT
        assert!(matches!(error, KociError::Offline { .. }), "{error:?}");
    }
}
