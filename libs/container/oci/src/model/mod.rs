//! OCI image manifest data types.

mod serialize;

use alloc::collections::BTreeMap;

use serde::{Deserialize, Deserializer};

/// Free-form annotation map attached to a manifest or descriptor.
pub type Annotations = BTreeMap<String, String>;

/// OCI manifest structure for a platform-specific image manifest or an index.
#[derive(Debug, Deserialize)]
pub struct Manifest {
    /// OCI schema version, absent when the source JSON omitted it.
    #[serde(default, rename = "schemaVersion")]
    pub schema_version: Option<u32>,
    /// Media type declared by the manifest, absent when omitted.
    #[serde(default, rename = "mediaType")]
    pub media_type: Option<String>,
    /// Image config descriptor, absent for indexes.
    #[serde(default)]
    pub config: Option<Descriptor>,
    /// Blobs making up the image filesystem, absent when omitted.
    #[serde(default)]
    pub layers: Option<Vec<Descriptor>>,
    /// Per-platform manifests when this manifest is an index, absent when omitted.
    #[serde(default)]
    pub manifests: Option<Vec<Descriptor>>,
    /// Free-form annotations attached to the manifest.
    #[serde(default, deserialize_with = "deserialize_annotations")]
    pub annotations: Option<Annotations>,
    /// Fields not modeled explicitly, preserved across round-trips.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Manifest {
    /// Layer descriptors, empty when the manifest omits the `layers` field.
    #[must_use = "callers need the layer descriptors"]
    pub fn layers(&self) -> &[Descriptor] {
        self.layers.as_deref().unwrap_or_default()
    }

    /// Index child descriptors, empty when the manifest omits the `manifests` field.
    #[must_use = "callers need the child descriptors"]
    pub fn manifests(&self) -> &[Descriptor] {
        self.manifests.as_deref().unwrap_or_default()
    }
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            schema_version: Some(2),
            media_type: None,
            config: None,
            layers: None,
            manifests: None,
            annotations: None,
            extra: BTreeMap::new(),
        }
    }
}

/// OCI descriptor used to reference a blob.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Descriptor {
    /// Media type of the referenced blob.
    #[serde(default, rename = "mediaType")]
    pub media_type: Option<String>,
    /// `sha256:...` digest of the blob content.
    pub digest: String,
    /// Byte length of the blob, absent when omitted.
    #[serde(default)]
    pub size: Option<u64>,
    /// Platform the blob targets, for index descriptors.
    #[serde(default)]
    pub platform: Option<Platform>,
    /// Free-form annotations attached to the descriptor.
    #[serde(default, deserialize_with = "deserialize_annotations")]
    pub annotations: Option<Annotations>,
    /// Fields not modeled explicitly, preserved across round-trips.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// Platform information for multi-architecture images.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Platform {
    /// CPU architecture such as `amd64`.
    #[serde(default)]
    pub architecture: Option<String>,
    /// Operating system such as `linux`.
    #[serde(default)]
    pub os: Option<String>,
    /// Fields not modeled explicitly, preserved across round-trips.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

fn deserialize_annotations<'de, D>(deserializer: D) -> Result<Option<Annotations>, D::Error>
where
    D: Deserializer<'de>,
{
    Annotations::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digest::sha256_hex;

    #[test]
    fn manifest_roundtrip_matches_captured_bytes_and_digest() {
        // ARRANGE
        let input = r#"{"layers":[{"annotations":{"io.containers.estargz.uncompressed-size":"33","containerd.io/snapshot/stargz/toc.digest":"sha256:toc"},"size":22,"mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","digest":"sha256:layer"}],"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{"size":11,"mediaType":"application/vnd.oci.image.config.v1+json","digest":"sha256:cfg"},"annotations":{"dev.example":"value"}}"#;
        let expected = r#"{"annotations":{"dev.example":"value"},"config":{"digest":"sha256:cfg","mediaType":"application/vnd.oci.image.config.v1+json","size":11},"layers":[{"annotations":{"containerd.io/snapshot/stargz/toc.digest":"sha256:toc","io.containers.estargz.uncompressed-size":"33"},"digest":"sha256:layer","mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","size":22}],"mediaType":"application/vnd.oci.image.manifest.v1+json","schemaVersion":2}"#;

        // ACT
        let manifest: Manifest = serde_json::from_str(input).expect("parse manifest");
        let bytes = serde_json::to_vec(&manifest).expect("serialize manifest");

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
    fn index_roundtrip_matches_captured_bytes_and_digest() {
        // ARRANGE
        let input = r#"{"schemaVersion":2,"manifests":[{"platform":{"os":"linux","architecture":"amd64"},"size":100,"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"sha256:amd"},{"digest":"sha256:arm","size":200,"platform":{"architecture":"arm64","os":"linux"},"mediaType":"application/vnd.oci.image.manifest.v1+json"}],"mediaType":"application/vnd.oci.image.index.v1+json"}"#;
        let expected = r#"{"manifests":[{"digest":"sha256:amd","mediaType":"application/vnd.oci.image.manifest.v1+json","platform":{"architecture":"amd64","os":"linux"},"size":100},{"digest":"sha256:arm","mediaType":"application/vnd.oci.image.manifest.v1+json","platform":{"architecture":"arm64","os":"linux"},"size":200}],"mediaType":"application/vnd.oci.image.index.v1+json","schemaVersion":2}"#;

        // ACT
        let manifest: Manifest = serde_json::from_str(input).expect("parse index");
        let bytes = serde_json::to_vec(&manifest).expect("serialize index");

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

    #[test]
    fn manifest_serialize_keeps_absent_optional_fields_absent() {
        // ARRANGE
        let input = r#"{"schemaVersion":2,"layers":[{"digest":"sha256:l","size":0}]}"#;
        let expected = r#"{"layers":[{"digest":"sha256:l","size":0}],"schemaVersion":2}"#;

        // ACT
        let manifest: Manifest = serde_json::from_str(input).expect("parse minimal manifest");
        let bytes = serde_json::to_vec(&manifest).expect("serialize minimal manifest");

        // ASSERT
        assert_eq!(
            String::from_utf8(bytes).expect("utf8 minimal manifest"),
            expected
        );
    }

    #[test]
    fn manifest_roundtrip_preserves_emptiness_and_absent_layers() {
        // ARRANGE
        let empty_manifests = r#"{"schemaVersion":2,"manifests":[]}"#;
        let empty_manifests_sorted = r#"{"manifests":[],"schemaVersion":2}"#;
        let bare = r#"{"schemaVersion":2}"#;

        // ACT
        let empty: Manifest = serde_json::from_str(empty_manifests).expect("parse empty manifests");
        let bare_manifest: Manifest = serde_json::from_str(bare).expect("parse bare manifest");

        // ASSERT
        assert_eq!(
            String::from_utf8(serde_json::to_vec(&empty).expect("serialize empty manifests"))
                .expect("utf8 empty manifests"),
            empty_manifests_sorted
        );
        assert_eq!(
            String::from_utf8(serde_json::to_vec(&bare_manifest).expect("serialize bare"))
                .expect("utf8 bare manifest"),
            bare
        );
    }

    #[test]
    fn descriptor_roundtrip_preserves_absent_size() {
        // ARRANGE
        let input = r#"{"layers":[{"digest":"sha256:l"}]}"#;

        // ACT
        let manifest: Manifest = serde_json::from_str(input).expect("parse manifest");
        let bytes = serde_json::to_vec(&manifest).expect("serialize manifest");

        // ASSERT
        assert_eq!(String::from_utf8(bytes).expect("utf8 manifest"), input);
    }

    #[test]
    fn manifest_roundtrip_preserves_absent_schema_version() {
        // ARRANGE
        let input = r#"{"layers":[]}"#;

        // ACT
        let manifest: Manifest = serde_json::from_str(input).expect("parse manifest");
        let bytes = serde_json::to_vec(&manifest).expect("serialize manifest");

        // ASSERT
        assert_eq!(String::from_utf8(bytes).expect("utf8 manifest"), input);
    }

    #[test]
    fn manifest_default_serializes_schema_version_two() {
        // ARRANGE
        let manifest = Manifest {
            layers: Some(Vec::new()),
            ..Manifest::default()
        };

        // ACT
        let bytes = serde_json::to_vec(&manifest).expect("serialize manifest");

        // ASSERT
        assert_eq!(
            String::from_utf8(bytes).expect("utf8 manifest"),
            r#"{"layers":[],"schemaVersion":2}"#
        );
    }

    #[test]
    fn manifest_parse_rejects_null_annotations() {
        // ARRANGE
        let input = r#"{"schemaVersion":2,"annotations":null}"#;

        // ACT
        let error =
            serde_json::from_str::<Manifest>(input).expect_err("null annotations must fail");

        // ASSERT
        assert!(
            error.to_string().contains("invalid type: null"),
            "expected a null type error, got {error}"
        );
    }
}
