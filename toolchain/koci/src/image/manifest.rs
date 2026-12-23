//! OCI manifest assembly.

use oci::media::{OCI_CONFIG_TYPE, OCI_LAYER_GZIP_TYPE, OCI_MANIFEST_TYPE};
use oci::model::{Annotations, Descriptor, Manifest};

use super::Blob;
use crate::error::Result;
use crate::stargz::LayerBlob;
use crate::stargz::toc::{DIGEST_ANNOTATION, UNCOMPRESSED_SIZE_ANNOTATION};

/// Describes a packed eStargz layer as an OCI layer descriptor.
#[must_use = "callers need the descriptor to write the manifest"]
pub(crate) fn layer_descriptor(layer: &LayerBlob) -> Descriptor {
    let mut annotations = Annotations::new();
    annotations.insert(DIGEST_ANNOTATION.to_owned(), layer.toc_digest.clone());
    annotations.insert(
        UNCOMPRESSED_SIZE_ANNOTATION.to_owned(),
        layer.uncompressed_size.to_string(),
    );

    Descriptor {
        media_type: Some(OCI_LAYER_GZIP_TYPE.to_owned()),
        digest: layer.digest.clone(),
        size: Some(layer.size),
        annotations: Some(annotations),
        ..Descriptor::default()
    }
}

/// Serializes a manifest for `config` and `layers`.
///
/// # Errors
///
/// Returns an error when the manifest JSON cannot be serialized.
pub(crate) fn build(
    config: &Blob,
    layers: Vec<Descriptor>,
    annotations: Option<Annotations>,
) -> Result<Vec<u8>> {
    let manifest = Manifest {
        media_type: Some(OCI_MANIFEST_TYPE.to_owned()),
        config: Some(Descriptor {
            media_type: Some(OCI_CONFIG_TYPE.to_owned()),
            digest: config.digest.clone(),
            size: Some(config.size),
            ..Descriptor::default()
        }),
        layers: Some(layers),
        annotations,
        ..Manifest::default()
    };

    Ok(serde_json::to_vec(&manifest)?)
}

#[cfg(test)]
mod tests {
    use oci::digest::sha256_hex;
    use oci::media::OCI_LAYER_GZIP_TYPE;

    use super::*;
    use crate::stargz::toc::{DIGEST_ANNOTATION, UNCOMPRESSED_SIZE_ANNOTATION};

    #[test]
    fn build_matches_captured_manifest_bytes_and_digest() {
        // ARRANGE
        let config = Blob {
            digest: "sha256:cfg".to_owned(),
            size: 11,
            bytes: Vec::new(),
        };
        let mut layer_annotations = Annotations::new();
        layer_annotations.insert(DIGEST_ANNOTATION.to_owned(), "sha256:toc".to_owned());
        layer_annotations.insert(UNCOMPRESSED_SIZE_ANNOTATION.to_owned(), "33".to_owned());
        let layer = Descriptor {
            media_type: Some(OCI_LAYER_GZIP_TYPE.to_owned()),
            digest: "sha256:layer".to_owned(),
            size: Some(22),
            annotations: Some(layer_annotations),
            ..Descriptor::default()
        };
        let mut annotations = Annotations::new();
        annotations.insert("dev.example".to_owned(), "value".to_owned());
        let expected = r#"{"annotations":{"dev.example":"value"},"config":{"digest":"sha256:cfg","mediaType":"application/vnd.oci.image.config.v1+json","size":11},"layers":[{"annotations":{"containerd.io/snapshot/stargz/toc.digest":"sha256:toc","io.containers.estargz.uncompressed-size":"33"},"digest":"sha256:layer","mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","size":22}],"mediaType":"application/vnd.oci.image.manifest.v1+json","schemaVersion":2}"#;

        // ACT
        let bytes = build(&config, vec![layer], Some(annotations)).expect("build manifest");

        // ASSERT
        assert_eq!(
            String::from_utf8(bytes.clone()).expect("utf8 manifest"),
            expected
        );
        assert_eq!(
            format!("sha256:{}", sha256_hex(&bytes)),
            "sha256:76ed3dcb9a2b71f308ef4aaf1ea475b8e4bbc54625c7b68e97f084904770b000"
        );
    }

    #[test]
    fn layer_descriptor_sets_estargz_media_type_and_annotations() {
        // ARRANGE
        let layer = LayerBlob {
            bytes: Vec::new(),
            digest: "sha256:layer".to_owned(),
            size: 22,
            uncompressed: "sha256:uncompressed".to_owned(),
            uncompressed_size: 33,
            toc_digest: "sha256:toc".to_owned(),
        };

        // ACT
        let descriptor = layer_descriptor(&layer);

        // ASSERT
        assert_eq!(descriptor.media_type.as_deref(), Some(OCI_LAYER_GZIP_TYPE));
        assert_eq!(
            descriptor
                .annotations
                .as_ref()
                .and_then(|annotations| annotations.get(DIGEST_ANNOTATION))
                .map(String::as_str),
            Some("sha256:toc")
        );
        assert_eq!(
            descriptor
                .annotations
                .as_ref()
                .and_then(|annotations| annotations.get(UNCOMPRESSED_SIZE_ANNOTATION))
                .map(String::as_str),
            Some("33")
        );
        assert_eq!(descriptor.platform, None);
        assert!(descriptor.extra.is_empty());
    }
}
