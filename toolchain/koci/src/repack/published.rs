//! Repacks a published image's layers into eStargz, in place.

use oci::digest::sha256_hex;
use oci::media::{OCI_MANIFEST_TYPE, canonical_manifest_type};
use oci::model::Manifest;
use oci_client::client::Client;
use oci_client::manifest;

use super::platform;
use crate::error::{KociError, Result};
use crate::image::upload;
use crate::progress::{Event, Operation, Phase, Reporter, Unit};

/// Repacks every platform of the image and returns the root manifest digest.
///
/// # Errors
///
/// Returns an error when the manifest cannot be fetched, a layer cannot be
/// repacked, or a registry write fails.
pub(crate) async fn run(
    client: &Client,
    tags: &[String],
    subject: &str,
    reporter: &dyn Reporter,
) -> Result<String> {
    reporter.report(Event::Started {
        operation: Operation::Repack,
        subject,
    });
    let tags = upload::effective_tags(client, tags)?;
    let reference = client.image().manifest_ref.clone();
    let root_bytes = manifest::fetch(client, &reference).await?;
    let root = oci::manifest::parse_bytes(&root_bytes)?;
    let media = canonical_manifest_type(root.media_type.as_deref());

    let (body, digest) = if root.manifests().is_empty() {
        reporter.report(Event::IndexFetched { platforms: 1 });
        repack_manifest(client, &root, reporter).await?
    } else {
        reporter.report(Event::IndexFetched {
            platforms: root.manifests().len(),
        });
        repack_index(client, root, reporter).await?
    };
    for tag in &tags {
        manifest::put(client, tag, media, body.clone()).await?;
        reporter.report(Event::ManifestPushed { reference: tag });
    }
    reporter.report(Event::Done {
        digest: &digest,
        tags: &tags,
    });

    Ok(digest)
}

async fn repack_index(
    client: &Client,
    mut index: Manifest,
    reporter: &dyn Reporter,
) -> Result<(Vec<u8>, String)> {
    let manifests = index
        .manifests
        .as_mut()
        .ok_or_else(|| KociError::PushError("index without manifests".to_owned()))?;
    let total = manifests.len();
    reporter.report(Event::PhaseStarted {
        phase: Phase::RepackPlatforms,
        label: "Repacking platforms",
        total: u64::try_from(total).unwrap_or(u64::MAX),
        unit: Unit::Items,
    });
    for (position, descriptor) in manifests.iter_mut().enumerate() {
        let source = descriptor.digest.clone();
        reporter.report(Event::Progress {
            phase: Phase::RepackPlatforms,
            current: u64::try_from(position.saturating_add(1)).unwrap_or(u64::MAX),
            total: u64::try_from(total).unwrap_or(u64::MAX),
        });
        let platform_bytes = manifest::fetch(client, &source).await?;
        let platform = oci::manifest::parse_bytes(&platform_bytes)?;
        let (body, digest) = repack_manifest(client, &platform, reporter).await?;
        let size = upload::blob_size(body.len())?;
        manifest::put(client, &digest, OCI_MANIFEST_TYPE, body).await?;

        descriptor.digest = digest;
        descriptor.size = Some(size);
        descriptor.media_type = Some(OCI_MANIFEST_TYPE.to_owned());
    }

    let bytes = serde_json::to_vec(&index)?;
    let digest = format!("sha256:{}", sha256_hex(&bytes));

    Ok((bytes, digest))
}

async fn repack_manifest(
    client: &Client,
    manifest: &Manifest,
    reporter: &dyn Reporter,
) -> Result<(Vec<u8>, String)> {
    let config = manifest
        .config
        .as_ref()
        .ok_or_else(|| KociError::PushError("manifest without a config descriptor".to_owned()))?;

    platform::repack(
        client,
        config,
        manifest.layers(),
        manifest.annotations.as_ref(),
        reporter,
    )
    .await
}
