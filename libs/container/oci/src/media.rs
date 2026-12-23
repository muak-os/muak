//! OCI and Docker media type constants.

/// Media type of an OCI image configuration blob.
pub const OCI_CONFIG_TYPE: &str = "application/vnd.oci.image.config.v1+json";
/// Media type of an uncompressed OCI tar layer.
pub const OCI_LAYER_TYPE: &str = "application/vnd.oci.image.layer.v1.tar";
/// Media type of a gzip-compressed OCI tar layer.
pub const OCI_LAYER_GZIP_TYPE: &str = "application/vnd.oci.image.layer.v1.tar+gzip";
/// Media type of an uncompressed Docker image layer.
pub const DOCKER_LAYER_TYPE: &str = "application/vnd.docker.image.rootfs.diff.tar";
/// Media type of a gzip-compressed Docker image layer.
pub const DOCKER_LAYER_GZIP_TYPE: &str = "application/vnd.docker.image.rootfs.diff.tar.gzip";
/// Media type of an OCI image manifest.
pub const OCI_MANIFEST_TYPE: &str = "application/vnd.oci.image.manifest.v1+json";
/// Media type of a Docker schema 2 image manifest.
pub const DOCKER_MANIFEST_TYPE: &str = "application/vnd.docker.distribution.manifest.v2+json";
/// Media type of an OCI image index.
pub const OCI_IMAGE_INDEX_TYPE: &str = "application/vnd.oci.image.index.v1+json";
/// Media type of a Docker schema 2 manifest list.
pub const DOCKER_MANIFEST_LIST_TYPE: &str =
    "application/vnd.docker.distribution.manifest.list.v2+json";

/// Accepted media types for OCI manifest requests.
pub const OCI_MANIFEST_ACCEPT_HEADERS: &[&str] = &[
    OCI_MANIFEST_TYPE,
    DOCKER_MANIFEST_TYPE,
    OCI_IMAGE_INDEX_TYPE,
    DOCKER_MANIFEST_LIST_TYPE,
];

/// Compression codec of a layer blob media type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerCompression {
    /// Gzip-compressed tar layer.
    Gzip,
    /// Uncompressed tar layer.
    Plain,
}

/// Whether `media_type` denotes an OCI image index or Docker manifest list.
#[must_use = "callers must branch on whether to recurse into child manifests"]
pub fn is_index(media_type: &str) -> bool {
    matches!(media_type, OCI_IMAGE_INDEX_TYPE | DOCKER_MANIFEST_LIST_TYPE)
}

/// Whether `media_type` denotes an OCI or Docker single-platform image manifest.
#[must_use = "callers must branch on whether the manifest describes an image"]
pub fn is_image_manifest(media_type: &str) -> bool {
    matches!(media_type, OCI_MANIFEST_TYPE | DOCKER_MANIFEST_TYPE)
}

/// Classify a layer media type by its compression codec.
#[must_use = "callers must branch on the layer codec"]
pub fn layer_compression(media_type: &str) -> Option<LayerCompression> {
    match media_type {
        OCI_LAYER_GZIP_TYPE | DOCKER_LAYER_GZIP_TYPE => Some(LayerCompression::Gzip),
        OCI_LAYER_TYPE | DOCKER_LAYER_TYPE => Some(LayerCompression::Plain),
        _ => None,
    }
}

/// Canonical media type for a known manifest or index, defaulting to OCI image manifest.
#[must_use = "callers need the content type to push the manifest"]
pub fn canonical_manifest_type(media_type: Option<&str>) -> &'static str {
    match media_type {
        Some(OCI_IMAGE_INDEX_TYPE) => OCI_IMAGE_INDEX_TYPE,
        Some(DOCKER_MANIFEST_LIST_TYPE) => DOCKER_MANIFEST_LIST_TYPE,
        Some(DOCKER_MANIFEST_TYPE) => DOCKER_MANIFEST_TYPE,
        _ => OCI_MANIFEST_TYPE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_predicate_matches_oci_and_docker_indexes() {
        // ARRANGE
        let indexes = [OCI_IMAGE_INDEX_TYPE, DOCKER_MANIFEST_LIST_TYPE];
        let manifests = [
            OCI_MANIFEST_TYPE,
            DOCKER_MANIFEST_TYPE,
            "application/x-custom",
        ];

        // ACT
        let index_results = indexes.map(is_index);
        let manifest_results = manifests.map(is_index);

        // ASSERT
        assert!(index_results.iter().all(|&result| result));
        assert!(manifest_results.iter().all(|&result| !result));
    }

    #[test]
    fn image_manifest_predicate_matches_oci_and_docker_manifests() {
        // ARRANGE
        let manifests = [OCI_MANIFEST_TYPE, DOCKER_MANIFEST_TYPE];
        let others = [
            OCI_IMAGE_INDEX_TYPE,
            DOCKER_MANIFEST_LIST_TYPE,
            "application/x-custom",
        ];

        // ACT
        let manifest_results = manifests.map(is_image_manifest);
        let other_results = others.map(is_image_manifest);

        // ASSERT
        assert!(manifest_results.iter().all(|&result| result));
        assert!(other_results.iter().all(|&result| !result));
    }

    #[test]
    fn layer_compression_classifies_known_layer_types() {
        // ARRANGE
        let gzip = [OCI_LAYER_GZIP_TYPE, DOCKER_LAYER_GZIP_TYPE];
        let plain = [OCI_LAYER_TYPE, DOCKER_LAYER_TYPE];

        // ACT
        let gzip_results = gzip.map(layer_compression);
        let plain_results = plain.map(layer_compression);
        let custom_result = layer_compression("application/x-custom");

        // ASSERT
        assert!(
            gzip_results
                .iter()
                .all(|&result| result == Some(LayerCompression::Gzip))
        );
        assert!(
            plain_results
                .iter()
                .all(|&result| result == Some(LayerCompression::Plain))
        );
        assert_eq!(custom_result, None);
    }

    #[test]
    fn canonical_manifest_type_preserves_known_types_and_defaults_others() {
        // ARRANGE
        let known = [
            (OCI_IMAGE_INDEX_TYPE, OCI_IMAGE_INDEX_TYPE),
            (DOCKER_MANIFEST_LIST_TYPE, DOCKER_MANIFEST_LIST_TYPE),
            (DOCKER_MANIFEST_TYPE, DOCKER_MANIFEST_TYPE),
            (OCI_MANIFEST_TYPE, OCI_MANIFEST_TYPE),
        ];

        // ACT
        let actual: Vec<&str> = known
            .iter()
            .map(|&(input, _)| canonical_manifest_type(Some(input)))
            .collect();
        let expected: Vec<&str> = known.iter().map(|&(_, expected)| expected).collect();
        let defaults = [None, Some("application/x-custom")].map(canonical_manifest_type);

        // ASSERT
        assert_eq!(actual, expected);
        assert_eq!(defaults, [OCI_MANIFEST_TYPE, OCI_MANIFEST_TYPE]);
    }
}
