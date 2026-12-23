//! Merging per-platform manifests into a multi-arch OCI image index.

use oci::arch::Arch;
use oci::digest::sha256_hex;
use oci::error::OciError;
use oci::media::{
    OCI_IMAGE_INDEX_TYPE, OCI_MANIFEST_ACCEPT_HEADERS, OCI_MANIFEST_TYPE, is_image_manifest,
    is_index,
};
use oci::model::{Descriptor, Manifest, Platform};
use oci_client::auth::Access;
use oci_client::client::Client;
use oci_client::{http, manifest};

use crate::error::{KociError, Result};
use crate::{registry, runtime};

/// One per-platform source of a merged index.
#[derive(Debug, Clone)]
pub struct Source {
    /// Platform architecture of the referenced manifest.
    pub arch: Arch,
    /// Tag or digest reference of the platform manifest.
    pub reference: String,
}

/// Parse an `ARCH=REF` source specification such as `amd64=v1-amd64`.
///
/// # Errors
///
/// Returns an error when the specification is not `ARCH=REF`, the
/// architecture is unknown, or the reference is empty.
pub fn parse_source(spec: &str) -> Result<Source> {
    let Some((arch, reference)) = spec.split_once('=') else {
        return Err(invalid_source(spec, "expected ARCH=REF"));
    };
    if reference.is_empty() {
        return Err(invalid_source(spec, "reference is empty"));
    }

    let arch = arch
        .parse::<Arch>()
        .map_err(|error| invalid_source(spec, &error))?;

    Ok(Source {
        arch,
        reference: reference.to_owned(),
    })
}

/// Merge per-platform manifests into an OCI image index in the registry.
///
/// # Errors
///
/// Returns an error when the session cannot be established, a source cannot
/// be fetched or verified, or the index cannot be pushed.
pub fn index(image: &str, tags: &[String], sources: &[Source]) -> Result<String> {
    runtime::runtime()?.block_on(assemble(image, tags, sources))
}

async fn assemble(image: &str, tags: &[String], sources: &[Source]) -> Result<String> {
    if tags.is_empty() {
        return Err(KociError::MergeError(
            "no tags provided for the merged index".to_owned(),
        ));
    }
    if sources.is_empty() {
        return Err(KociError::MergeError(
            "no sources provided for the merged index".to_owned(),
        ));
    }
    validate_platforms(sources)?;

    let client = registry::connect(image, Access::PullPush).await?;
    let mut descriptors = Vec::with_capacity(sources.len());
    for source in sources {
        descriptors.push(resolve_descriptor(&client, source).await?);
    }

    let index = build_index(descriptors)?;
    let digest = format!("sha256:{}", sha256_hex(&index));
    for tag in tags {
        manifest::put(&client, tag, OCI_IMAGE_INDEX_TYPE, index.clone()).await?;
    }

    Ok(digest)
}

/// Reject duplicate platform architectures in the source list.
fn validate_platforms(sources: &[Source]) -> Result<()> {
    for (position, source) in sources.iter().enumerate() {
        if sources
            .iter()
            .take(position)
            .any(|other| other.arch == source.arch)
        {
            return Err(KociError::MergeError(format!(
                "duplicate source for architecture {}",
                source.arch
            )));
        }
    }
    Ok(())
}

/// Fetch one source manifest and describe it for the index.
async fn resolve_descriptor(client: &Client, source: &Source) -> Result<Descriptor> {
    let url = manifest::build_url(client.image(), &source.reference);
    let resp = http::get(
        client.http(),
        &url,
        client.authorization(),
        OCI_MANIFEST_ACCEPT_HEADERS,
    )
    .await?;
    let media_type = validate_media_type(
        resp.headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
    )?;
    let body = http::collect_body(resp, &url).await?;
    let digest = verify_digest(&source.reference, &body)?;

    Ok(Descriptor {
        media_type: Some(media_type),
        digest,
        size: Some(manifest_size(body.len())?),
        platform: Some(Platform {
            architecture: Some(source.arch.as_str().to_owned()),
            os: Some("linux".to_owned()),
            ..Platform::default()
        }),
        ..Descriptor::default()
    })
}

/// Validate the manifest media type of a source response, defaulting to OCI.
fn validate_media_type(media_type: Option<&str>) -> Result<String> {
    let media_type = media_type.unwrap_or(OCI_MANIFEST_TYPE);

    if is_image_manifest(media_type) {
        Ok(media_type.to_owned())
    } else if is_index(media_type) {
        Err(KociError::MergeError(
            "source is already a multi-arch index; sources must be image manifests".to_owned(),
        ))
    } else {
        Err(KociError::MergeError(format!(
            "unsupported manifest media type '{media_type}'"
        )))
    }
}

/// Compute the manifest digest, verifying it against a `sha256:` reference.
fn verify_digest(reference: &str, body: &[u8]) -> Result<String> {
    let digest = format!("sha256:{}", sha256_hex(body));
    if reference.starts_with("sha256:") && reference != digest {
        return Err(OciError::DigestMismatch {
            resource: format!("source manifest {reference}"),
            expected: reference.to_owned(),
            actual: digest,
        }
        .into());
    }

    Ok(digest)
}

/// Convert a manifest byte length into a descriptor size.
fn manifest_size(len: usize) -> Result<u64> {
    u64::try_from(len)
        .map_err(|error| KociError::MergeError(format!("manifest size out of range: {error}")))
}

/// Serialize the OCI index wrapping the given descriptors.
fn build_index(descriptors: Vec<Descriptor>) -> Result<Vec<u8>> {
    let index = Manifest {
        media_type: Some(OCI_IMAGE_INDEX_TYPE.to_owned()),
        manifests: Some(descriptors),
        ..Manifest::default()
    };

    Ok(serde_json::to_vec(&index)?)
}

/// Build an invalid-source error for a specification.
fn invalid_source(spec: &str, details: &str) -> KociError {
    KociError::MergeError(format!("invalid source '{spec}': {details}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(spec: &str) -> Source {
        parse_source(spec).expect("parse source")
    }

    #[test]
    fn parse_source_reads_tag_and_digest_references() {
        // ARRANGE / ACT
        let tag = source("amd64=v1-amd64");
        let digest = source("arm64=sha256:abc123");

        // ASSERT
        assert_eq!(tag.arch, Arch::Amd64);
        assert_eq!(tag.reference, "v1-amd64");
        assert_eq!(digest.arch, Arch::Arm64);
        assert_eq!(digest.reference, "sha256:abc123");
    }

    #[test]
    fn parse_source_rejects_malformed_specifications() {
        // ARRANGE / ACT / ASSERT
        let error = parse_source("v1-amd64").expect_err("missing arch should fail");
        assert!(matches!(error, KociError::MergeError(_)));

        let error = parse_source("mips=v1").expect_err("unknown arch should fail");
        assert!(matches!(error, KociError::MergeError(_)));

        let error = parse_source("amd64=").expect_err("empty ref should fail");
        assert!(matches!(error, KociError::MergeError(_)));
    }

    #[test]
    fn verify_digest_accepts_tags_and_matching_digests() {
        // ARRANGE
        let body = b"manifest-bytes";

        // ACT
        let from_tag = verify_digest("v1-amd64", body).expect("verify tag source");
        let from_digest = verify_digest(&from_tag, body).expect("verify digest source");

        // ASSERT
        assert_eq!(from_tag, from_digest);
        assert!(from_tag.starts_with("sha256:"));
    }

    #[test]
    fn verify_digest_rejects_digest_references_with_wrong_content() {
        // ARRANGE
        let body = b"manifest-bytes";

        // ACT
        let error =
            verify_digest("sha256:deadbeef", body).expect_err("digest mismatch should fail");

        // ASSERT
        assert!(matches!(
            error,
            KociError::Oci(OciError::DigestMismatch { .. })
        ));
    }

    #[test]
    fn validate_media_type_accepts_image_manifests_only() {
        // ARRANGE / ACT / ASSERT
        assert_eq!(
            validate_media_type(Some(OCI_MANIFEST_TYPE)).expect("image manifests are accepted"),
            OCI_MANIFEST_TYPE
        );
        assert!(
            validate_media_type(Some(OCI_IMAGE_INDEX_TYPE)).is_err(),
            "indexes are rejected"
        );
        assert_eq!(
            validate_media_type(None).expect("missing content type falls back to OCI"),
            OCI_MANIFEST_TYPE
        );
    }

    #[test]
    fn build_index_serializes_schema_version_and_descriptors() {
        // ARRANGE
        let descriptors = vec![Descriptor {
            media_type: Some(OCI_MANIFEST_TYPE.to_owned()),
            digest: "sha256:abc".to_owned(),
            size: Some(123),
            platform: Some(Platform {
                architecture: Some("amd64".to_owned()),
                os: Some("linux".to_owned()),
                ..Platform::default()
            }),
            ..Descriptor::default()
        }];

        // ACT
        let bytes = build_index(descriptors).expect("build index");

        // ASSERT
        let parsed: serde_json::Value = serde_json::from_slice(&bytes).expect("parse index");
        assert_eq!(
            parsed
                .get("schemaVersion")
                .and_then(serde_json::Value::as_u64),
            Some(2)
        );
        assert_eq!(
            parsed.get("mediaType").and_then(serde_json::Value::as_str),
            Some("application/vnd.oci.image.index.v1+json")
        );

        let manifests = parsed
            .get("manifests")
            .and_then(serde_json::Value::as_array)
            .expect("manifests array");
        let descriptor = manifests.first().expect("first descriptor");
        assert_eq!(
            descriptor.get("digest").and_then(serde_json::Value::as_str),
            Some("sha256:abc")
        );
        assert_eq!(
            descriptor.get("size").and_then(serde_json::Value::as_u64),
            Some(123)
        );
        assert_eq!(
            descriptor
                .get("platform")
                .and_then(|platform| platform.get("os"))
                .and_then(serde_json::Value::as_str),
            Some("linux")
        );
    }

    #[test]
    fn build_index_matches_captured_bytes_and_digest() {
        // ARRANGE
        let descriptors = vec![
            Descriptor {
                media_type: Some(OCI_MANIFEST_TYPE.to_owned()),
                digest: "sha256:amd".to_owned(),
                size: Some(100),
                platform: Some(Platform {
                    architecture: Some("amd64".to_owned()),
                    os: Some("linux".to_owned()),
                    ..Platform::default()
                }),
                ..Descriptor::default()
            },
            Descriptor {
                media_type: Some(OCI_MANIFEST_TYPE.to_owned()),
                digest: "sha256:arm".to_owned(),
                size: Some(200),
                platform: Some(Platform {
                    architecture: Some("arm64".to_owned()),
                    os: Some("linux".to_owned()),
                    ..Platform::default()
                }),
                ..Descriptor::default()
            },
        ];
        let expected = r#"{"manifests":[{"digest":"sha256:amd","mediaType":"application/vnd.oci.image.manifest.v1+json","platform":{"architecture":"amd64","os":"linux"},"size":100},{"digest":"sha256:arm","mediaType":"application/vnd.oci.image.manifest.v1+json","platform":{"architecture":"arm64","os":"linux"},"size":200}],"mediaType":"application/vnd.oci.image.index.v1+json","schemaVersion":2}"#;

        // ACT
        let bytes = build_index(descriptors).expect("build index");

        // ASSERT
        assert_eq!(
            String::from_utf8(bytes.clone()).expect("utf8 index"),
            expected
        );
        assert_eq!(
            format!("sha256:{}", sha256_hex(&bytes)),
            "sha256:aef295a61aa2e23b2275b0a66eec478688b71e7986eb6d1f7dfb121b38fb5b6a"
        );
    }
}
