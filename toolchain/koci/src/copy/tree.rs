//! Manifest tree inspection for raw-byte image copies.

use oci::model::Manifest;

use crate::error::{KociError, Result};

/// Read the media type a manifest declares for itself.
///
/// # Errors
///
/// Returns an error when the manifest is not valid JSON or declares no media
/// type.
pub(crate) fn media_type(manifest: &[u8]) -> Result<String> {
    let parsed = parse_manifest(manifest)?;
    parsed
        .media_type
        .ok_or_else(|| KociError::CopyError("manifest declares no mediaType".to_owned()))
}

/// Digests of the child manifests an index references, in declaration order.
///
/// # Errors
///
/// Returns an error when the index is not valid JSON or a child carries no
/// digest.
pub(crate) fn children(index: &[u8]) -> Result<Vec<String>> {
    let parsed = parse_manifest(index)?;
    let manifests = parsed
        .manifests
        .ok_or_else(|| KociError::CopyError("index carries no manifests array".to_owned()))?;

    Ok(manifests.into_iter().map(|child| child.digest).collect())
}

/// Digests and sizes of the config and layer blobs an image manifest references.
///
/// # Errors
///
/// Returns an error when the manifest is not valid JSON or a descriptor
/// carries no digest.
pub(crate) fn blobs(manifest: &[u8]) -> Result<Vec<(String, u64)>> {
    let parsed = parse_manifest(manifest)?;
    let config = parsed
        .config
        .ok_or_else(|| KociError::CopyError("manifest carries no config section".to_owned()))?;
    let layers = parsed
        .layers
        .ok_or_else(|| KociError::CopyError("manifest carries no layers array".to_owned()))?;

    let mut blobs = Vec::with_capacity(layers.len().saturating_add(1));
    blobs.push((config.digest, config.size.unwrap_or(0)));
    blobs.extend(
        layers
            .into_iter()
            .map(|layer| (layer.digest, layer.size.unwrap_or(0))),
    );

    Ok(blobs)
}

fn parse_manifest(json: &[u8]) -> Result<Manifest> {
    serde_json::from_slice(json).map_err(|error| match error.classify() {
        serde_json::error::Category::Data => {
            KociError::CopyError(format!("manifest has an invalid shape: {error}"))
        }
        serde_json::error::Category::Io
        | serde_json::error::Category::Syntax
        | serde_json::error::Category::Eof => KociError::SerializationError(error),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"{
        "mediaType": "application/vnd.oci.image.index.v1+json",
        "manifests": [
            {"digest": "sha256:aaa", "mediaType": "application/vnd.oci.image.manifest.v1+json"},
            {"digest": "sha256:bbb", "mediaType": "application/vnd.oci.image.manifest.v1+json"}
        ]
    }"#;

    const MANIFEST: &str = r#"{
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "config": {"digest": "sha256:ccc"},
        "layers": [
            {"digest": "sha256:ddd"},
            {"digest": "sha256:eee"}
        ]
    }"#;

    #[test]
    fn media_type_reads_the_declared_type() {
        // ARRANGE
        let expected = "application/vnd.oci.image.index.v1+json";

        // ACT
        let media_type = media_type(INDEX.as_bytes()).expect("read media type");

        // ASSERT
        assert_eq!(media_type, expected);
    }

    #[test]
    fn media_type_rejects_missing_declaration() {
        // ARRANGE
        let manifest = r#"{"schemaVersion": 2}"#;

        // ACT
        let error = media_type(manifest.as_bytes()).expect_err("missing mediaType must fail");

        // ASSERT
        assert!(matches!(error, KociError::CopyError(_)));
    }

    #[test]
    fn children_lists_child_digests_in_order() {
        // ARRANGE
        let expected = vec!["sha256:aaa".to_owned(), "sha256:bbb".to_owned()];

        // ACT
        let children = children(INDEX.as_bytes()).expect("read children");

        // ASSERT
        assert_eq!(children, expected);
    }

    #[test]
    fn children_accepts_an_explicit_empty_manifests_array() {
        // ARRANGE
        let index = br#"{"manifests": []}"#;

        // ACT
        let children = children(index).expect("read empty children");

        // ASSERT
        assert_eq!(children, Vec::<String>::new());
    }

    #[test]
    fn children_rejects_missing_manifests_array() {
        // ARRANGE
        let index = br#"{"mediaType": "application/vnd.oci.image.index.v1+json"}"#;

        // ACT
        let error = children(index).expect_err("missing manifests must fail");

        // ASSERT
        assert!(matches!(error, KociError::CopyError(_)));
    }

    #[test]
    fn blobs_collects_config_and_layers_with_sizes() {
        // ARRANGE
        let expected = vec![
            ("sha256:ccc".to_owned(), 0),
            ("sha256:ddd".to_owned(), 0),
            ("sha256:eee".to_owned(), 0),
        ];

        // ACT
        let blobs = blobs(MANIFEST.as_bytes()).expect("read blobs");

        // ASSERT
        assert_eq!(blobs, expected);
    }

    #[test]
    fn blobs_rejects_descriptors_without_digest() {
        // ARRANGE
        let manifest = r#"{"config": {}, "layers": []}"#;

        // ACT
        let error = blobs(manifest.as_bytes()).expect_err("missing descriptor digest must fail");

        // ASSERT
        assert!(matches!(error, KociError::CopyError(_)));
    }

    #[test]
    fn invalid_json_maps_to_serialization_error() {
        // ARRANGE
        let invalid = b"not json";

        // ACT
        let error = media_type(invalid).expect_err("invalid JSON must fail");

        // ASSERT
        assert!(matches!(error, KociError::SerializationError(_)));
    }

    #[test]
    fn missing_layers_shape_maps_to_copy_error() {
        // ARRANGE
        let manifest = r#"{"config": {"digest": "sha256:ccc", "size": 1}}"#;

        // ACT
        let error = blobs(manifest.as_bytes()).expect_err("missing layers must fail");

        // ASSERT
        assert!(matches!(error, KociError::CopyError(_)));
    }

    #[test]
    fn wrong_layers_shape_maps_to_copy_error_with_details() {
        // ARRANGE
        let manifest = r#"{"config": {"digest": "sha256:ccc"}, "layers": {}}"#;

        // ACT
        let error = blobs(manifest.as_bytes()).expect_err("wrong layers shape must fail");

        // ASSERT
        assert!(
            matches!(error, KociError::CopyError(ref message) if message.contains("invalid type")),
            "wrong layers shape must surface the serde error, got {error}"
        );
    }
}
