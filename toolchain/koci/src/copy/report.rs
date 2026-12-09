//! Blob transfer progress for raw-byte image copies.

use oci_client::blob;
use oci_client::blob::report::BlobProgress;
use oci_client::client::Client;

use crate::error::Result;
use crate::progress::{ByteSample, Event, Phase, Reporter};

// Byte progress of one copied blob, reported against its layer index.
struct CopyReporter<'a>(&'a dyn Reporter, usize);

impl BlobProgress for CopyReporter<'_> {
    fn progress(&self, sent: u64, total: u64) {
        self.0.bytes(ByteSample {
            phase: Phase::CopyBlobs,
            index: Some(self.1),
            current: sent,
            total,
        });
    }
}

/// Stream one blob from `src` to `dst`, unless the destination already holds it.
///
/// # Errors
///
/// Returns an error when the destination check or the blob transfer fails.
pub(crate) async fn transfer_blob(
    src: &Client,
    dst: &Client,
    digest: &str,
    size: u64,
    index: usize,
    reporter: &dyn Reporter,
) -> Result<()> {
    if blob::exists(dst, digest).await? {
        reporter.report(Event::ItemSkipped {
            phase: Phase::CopyBlobs,
            digest,
        });
        reporter.report(Event::ItemDone {
            phase: Phase::CopyBlobs,
            index,
            size,
            digest,
        });
        return Ok(());
    }

    blob::transfer(src, dst, digest, size, &CopyReporter(reporter, index)).await?;
    reporter.report(Event::ItemDone {
        phase: Phase::CopyBlobs,
        index,
        size,
        digest,
    });

    Ok(())
}
