//! Pure OCI manifest operations.

use serde::Deserialize;

use crate::error::{OciError, Result};
use crate::media::OCI_MANIFEST_TYPE;
use crate::model::{Descriptor, Manifest, Platform};

#[derive(Deserialize)]
struct ConfigPlatform {
    #[serde(default)]
    architecture: Option<String>,
    #[serde(default)]
    os: Option<String>,
}

/// Parse manifest JSON into a [`Manifest`].
///
/// # Errors
///
/// Returns an error when the JSON does not describe a valid manifest.
pub fn parse(json: &str) -> Result<Manifest> {
    parse_bytes(json.as_bytes())
}

/// Parse manifest JSON bytes into a [`Manifest`], without a text copy.
///
/// # Errors
///
/// Returns an error when the bytes do not describe a valid manifest.
pub fn parse_bytes(json: &[u8]) -> Result<Manifest> {
    serde_json::from_slice(json)
        .map_err(|error| OciError::Parse(format!("Failed to parse manifest: {error}")))
}

/// Select the matching platform manifest for the requested target architecture.
///
/// # Errors
///
/// Returns an error when no Linux descriptor matches the target architecture.
pub fn select_platform<'a>(
    manifests: &'a [Descriptor],
    target_arch: &str,
) -> Result<&'a Descriptor> {
    manifests
        .iter()
        .find(|descriptor| {
            descriptor
                .platform
                .as_ref()
                .is_some_and(|platform| platform_matches(platform, target_arch))
        })
        .ok_or_else(|| {
            OciError::InvalidFormat(format!(
                "No linux/{target_arch} manifest found in manifest list"
            ))
        })
}

/// Whether `platform` targets the Linux `target_arch` platform.
#[must_use = "callers must branch on whether the layer fits the target"]
pub fn platform_matches(platform: &Platform, target_arch: &str) -> bool {
    platform.architecture.as_deref() == Some(target_arch) && platform.os.as_deref() == Some("linux")
}

/// Parse the platform fields of an image config blob.
///
/// # Errors
///
/// Returns an error when the JSON does not describe an image config.
pub fn config_platform(config_json: &str) -> Result<Platform> {
    serde_json::from_str::<ConfigPlatform>(config_json)
        .map(|config| Platform {
            architecture: config.architecture,
            os: config.os,
            ..Platform::default()
        })
        .map_err(|error| OciError::Parse(format!("Failed to parse image config: {error}")))
}

/// Set one manifest annotation, preserving the others, and serialize the manifest with its content type.
///
/// # Errors
///
/// Returns an error when the manifest is not a JSON object or the annotations entry is not a JSON object.
pub fn with_annotation(manifest_json: &str, key: &str, value: &str) -> Result<(Vec<u8>, String)> {
    let mut manifest = parse_for_annotation(manifest_json)?;
    manifest
        .annotations
        .get_or_insert_with(Default::default)
        .insert(key.to_owned(), value.to_owned());
    let content_type = manifest
        .media_type
        .as_deref()
        .unwrap_or(OCI_MANIFEST_TYPE)
        .to_owned();

    let body = serde_json::to_vec(&manifest)?;

    Ok((body, content_type))
}

fn parse_for_annotation(manifest_json: &str) -> Result<Manifest> {
    serde_json::from_str(manifest_json).map_err(|error| {
        if matches!(error.classify(), serde_json::error::Category::Data) {
            OciError::InvalidFormat(format!("Invalid manifest: {error}"))
        } else {
            OciError::Parse(format!("Failed to parse manifest JSON: {error}"))
        }
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::arch;

    fn descriptor(digest: &str, architecture: Option<&str>, os: Option<&str>) -> Descriptor {
        Descriptor {
            media_type: None,
            digest: digest.to_owned(),
            size: Some(0),
            platform: Some(Platform {
                architecture: architecture.map(str::to_owned),
                os: os.map(str::to_owned),
                ..Platform::default()
            }),
            annotations: None,
            ..Descriptor::default()
        }
    }

    #[test]
    fn parse_invalid_manifest_returns_error() {
        // ARRANGE / ACT
        let result = parse("not json");

        // ASSERT
        assert!(matches!(result, Err(OciError::Parse(_))));
    }

    #[test]
    fn parse_bytes_reads_the_same_manifest_as_parse() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"config":{"digest":"sha256:cfg"},"layers":[]}"#;

        // ACT
        let from_bytes = parse_bytes(manifest_json.as_bytes()).expect("parse manifest bytes");
        let from_text = parse(manifest_json).expect("parse manifest text");

        // ASSERT
        assert_eq!(from_bytes.config, from_text.config);
        assert_eq!(from_bytes.layers().len(), from_text.layers().len());
    }

    #[test]
    fn parse_bytes_rejects_non_utf8_bytes() {
        // ARRANGE
        let manifest_bytes = b"{\"layers\":[{\"digest\":\"\xff\"}]}";

        // ACT
        let result = parse_bytes(manifest_bytes);

        // ASSERT
        assert!(matches!(result, Err(OciError::Parse(_))));
    }

    #[test]
    fn parse_manifest_with_layers_and_platforms() {
        // ARRANGE
        let manifest_json = r#"{
            "schemaVersion": 2,
            "layers": [{
                "mediaType": "application/vnd.oci.image.layer.v1.tar",
                "digest": "sha256:abc"
            }],
            "manifests": [{
                "digest": "sha256:def",
                "platform": {
                    "architecture": "amd64",
                    "os": "linux"
                }
            }]
        }"#;

        // ACT
        let manifest = parse(manifest_json).expect("parse manifest");

        // ASSERT
        assert_eq!(manifest.layers().len(), 1);
        assert_eq!(
            manifest
                .layers()
                .first()
                .and_then(|layer| layer.media_type.as_deref()),
            Some("application/vnd.oci.image.layer.v1.tar")
        );
        assert_eq!(manifest.manifests().len(), 1);
        assert_eq!(
            manifest
                .manifests()
                .first()
                .expect("manifest should include a platform descriptor")
                .platform
                .as_ref()
                .and_then(|platform| platform.architecture.as_deref()),
            Some("amd64")
        );
    }

    #[test]
    fn select_platform_ignores_descriptor_without_platform() {
        // ARRANGE
        let manifests = vec![
            Descriptor {
                media_type: None,
                digest: "sha256:no-platform".to_owned(),
                size: Some(0),
                platform: None,
                annotations: None,
                ..Descriptor::default()
            },
            descriptor("sha256:match", Some("amd64"), Some("linux")),
        ];

        // ACT
        let selected = select_platform(&manifests, "amd64").expect("select matching manifest");

        // ASSERT
        assert_eq!(selected.digest, "sha256:match");
    }

    #[test]
    fn select_platform_rejects_non_linux_match() {
        // ARRANGE
        let manifests = vec![descriptor("sha256:wrong-os", Some("amd64"), Some("darwin"))];

        // ACT
        let error = select_platform(&manifests, "amd64").expect_err("selection should fail");

        // ASSERT
        assert!(matches!(error, OciError::InvalidFormat(_)));
    }

    #[test]
    fn select_platform_prefers_host_linux_match() {
        // ARRANGE
        let manifests = vec![
            descriptor(
                "sha256:wrong-os",
                Some(arch::host().as_str()),
                Some("windows"),
            ),
            descriptor("sha256:match", Some(arch::host().as_str()), Some("linux")),
            descriptor("sha256:wrong-arch", Some("arm64"), Some("linux")),
        ];

        // ACT
        let selected =
            select_platform(&manifests, arch::host().as_str()).expect("select matching manifest");

        // ASSERT
        assert_eq!(selected.digest, "sha256:match");
    }

    #[test]
    fn select_platform_errors_without_matching_target() {
        // ARRANGE
        let manifests = vec![
            descriptor("sha256:first", Some("arm64"), Some("windows")),
            descriptor("sha256:second", Some("386"), Some("linux")),
        ];

        // ACT
        let result = select_platform(&manifests, "amd64");

        // ASSERT
        assert!(matches!(result, Err(OciError::InvalidFormat(_))));
    }

    #[test]
    fn select_platform_errors_for_empty_manifest_list() {
        // ARRANGE / ACT
        let result = select_platform(&[], "amd64");

        // ASSERT
        assert!(matches!(result, Err(OciError::InvalidFormat(_))));
    }

    #[test]
    fn parse_manifest_captures_config_descriptor() {
        // ARRANGE
        let manifest_json = r#"{
            "schemaVersion": 2,
            "config": {
                "mediaType": "application/vnd.oci.image.config.v1+json",
                "digest": "sha256:cfg"
            },
            "layers": []
        }"#;

        // ACT
        let manifest = parse(manifest_json).expect("parse manifest");

        // ASSERT
        assert_eq!(
            manifest
                .config
                .as_ref()
                .map(|config| config.digest.as_str()),
            Some("sha256:cfg")
        );
    }

    #[test]
    fn platform_matches_accepts_target_linux() {
        // ARRANGE
        let platform = Platform {
            architecture: Some("arm64".to_owned()),
            os: Some("linux".to_owned()),
            ..Platform::default()
        };

        // ACT / ASSERT
        assert!(platform_matches(&platform, "arm64"));
        assert!(!platform_matches(&platform, "amd64"));
    }

    #[test]
    fn platform_matches_rejects_other_os_and_missing_fields() {
        // ARRANGE
        let darwin = Platform {
            architecture: Some("amd64".to_owned()),
            os: Some("darwin".to_owned()),
            ..Platform::default()
        };
        let unknown = Platform::default();

        // ACT / ASSERT
        assert!(!platform_matches(&darwin, "amd64"));
        assert!(!platform_matches(&unknown, "amd64"));
    }

    #[test]
    fn config_platform_reads_architecture_and_os() {
        // ARRANGE
        let config_json = r#"{"architecture":"amd64","os":"linux","rootfs":{"type":"layers"}}"#;

        // ACT
        let platform = config_platform(config_json).expect("parse config platform");

        // ASSERT
        assert_eq!(platform.architecture.as_deref(), Some("amd64"));
        assert_eq!(platform.os.as_deref(), Some("linux"));
    }

    #[test]
    fn config_platform_rejects_invalid_json() {
        // ARRANGE / ACT
        let result = config_platform("not json");

        // ASSERT
        assert!(matches!(result, Err(OciError::Parse(_))));
    }

    #[test]
    fn config_platform_drops_unmodeled_config_fields() {
        // ARRANGE
        let config_json = r#"{"architecture":"amd64","os":"linux","config":{"Labels":{"a":"b"}},"rootfs":{"type":"layers","diff_ids":["sha256:abc"]},"history":[{"created_by":"x"}]}"#;

        // ACT
        let platform = config_platform(config_json).expect("parse config platform");

        // ASSERT
        assert_eq!(platform.architecture.as_deref(), Some("amd64"));
        assert_eq!(platform.os.as_deref(), Some("linux"));
        assert!(platform.extra.is_empty());
    }

    #[test]
    fn with_annotation_sets_key_and_preserves_others() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"annotations":{"dev.example.sig":"AA"},"mediaType":"application/vnd.oci.image.manifest.v1+json","layers":[]}"#;

        // ACT
        let (body, content_type) =
            with_annotation(manifest_json, "dev.example.sizes", "{}").expect("annotate manifest");

        // ASSERT
        let annotated: Value = serde_json::from_slice(&body).expect("parse annotated manifest");
        let annotations = annotated
            .get("annotations")
            .and_then(Value::as_object)
            .expect("annotated manifest must keep its annotations object");
        assert_eq!(
            annotations.get("dev.example.sig").and_then(Value::as_str),
            Some("AA")
        );
        assert_eq!(
            annotations.get("dev.example.sizes").and_then(Value::as_str),
            Some("{}")
        );
        assert_eq!(content_type, "application/vnd.oci.image.manifest.v1+json");
    }

    #[test]
    fn with_annotation_creates_annotations_map_and_defaults_content_type() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"layers":[]}"#;

        // ACT
        let (body, content_type) =
            with_annotation(manifest_json, "dev.example.sizes", "{}\"").expect("annotate manifest");

        // ASSERT
        let annotated: Value = serde_json::from_slice(&body).expect("parse annotated manifest");
        assert_eq!(
            annotated
                .get("annotations")
                .and_then(|annotations| annotations.get("dev.example.sizes"))
                .and_then(Value::as_str),
            Some("{}\"")
        );
        assert_eq!(content_type, "application/vnd.oci.image.manifest.v1+json");
    }

    #[test]
    fn with_annotation_rejects_non_object_manifest() {
        // ARRANGE / ACT
        let error =
            with_annotation("[]", "dev.example.sizes", "{}").expect_err("annotate should fail");

        // ASSERT
        assert!(matches!(error, OciError::InvalidFormat(_)));
    }

    #[test]
    fn with_annotation_rejects_non_object_annotations() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"annotations":[],"layers":[]}"#;

        // ACT
        let error = with_annotation(manifest_json, "dev.example.sizes", "{}")
            .expect_err("annotate should fail");

        // ASSERT
        assert!(matches!(error, OciError::InvalidFormat(_)));
    }

    #[test]
    fn with_annotation_rejects_null_annotations() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"annotations":null,"layers":[]}"#;

        // ACT
        let error = with_annotation(manifest_json, "dev.example.sizes", "{}")
            .expect_err("annotate should fail");

        // ASSERT
        assert!(matches!(error, OciError::InvalidFormat(_)));
    }

    #[test]
    fn with_annotation_rejects_non_string_annotation_value() {
        // ARRANGE
        let manifest_json =
            r#"{"schemaVersion":2,"annotations":{"dev.example.sizes":1},"layers":[]}"#;

        // ACT
        let error = with_annotation(manifest_json, "dev.example.sizes", "{}")
            .expect_err("annotate should fail");

        // ASSERT
        assert!(matches!(error, OciError::InvalidFormat(_)));
    }

    #[test]
    fn with_annotation_rejects_missing_descriptor_digest() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"layers":[{"size":1}]}"#;

        // ACT
        let error = with_annotation(manifest_json, "dev.example.sizes", "{}")
            .expect_err("annotate should fail");

        // ASSERT
        assert!(matches!(error, OciError::InvalidFormat(_)));
    }

    #[test]
    fn with_annotation_keeps_malformed_json_as_parse_error() {
        // ARRANGE / ACT
        let error = with_annotation("not json", "dev.example.sizes", "{}")
            .expect_err("annotate should fail");

        // ASSERT
        assert!(matches!(error, OciError::Parse(_)));
    }

    #[test]
    fn with_annotation_preserves_empty_manifests_without_adding_layers() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"manifests":[]}"#;
        let expected =
            r#"{"annotations":{"dev.example.sizes":"{}"},"manifests":[],"schemaVersion":2}"#;

        // ACT
        let (body, _) =
            with_annotation(manifest_json, "dev.example.sizes", "{}").expect("annotate manifest");

        // ASSERT
        assert_eq!(String::from_utf8(body).expect("utf8 body"), expected);
    }

    #[test]
    fn with_annotation_preserves_absent_layers_and_schema_version() {
        // ARRANGE
        let manifest_json = r#"{"mediaType":"application/vnd.oci.artifact.manifest.v1+json"}"#;
        let expected = r#"{"annotations":{"dev.example.sizes":"{}"},"mediaType":"application/vnd.oci.artifact.manifest.v1+json"}"#;

        // ACT
        let (body, content_type) =
            with_annotation(manifest_json, "dev.example.sizes", "{}").expect("annotate manifest");

        // ASSERT
        assert_eq!(String::from_utf8(body).expect("utf8 body"), expected);
        assert_eq!(
            content_type,
            "application/vnd.oci.artifact.manifest.v1+json"
        );
    }

    #[test]
    fn with_annotation_preserves_explicit_empty_layers() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"layers":[]}"#;
        let expected =
            r#"{"annotations":{"dev.example.sizes":"{}"},"layers":[],"schemaVersion":2}"#;

        // ACT
        let (body, _) =
            with_annotation(manifest_json, "dev.example.sizes", "{}").expect("annotate manifest");

        // ASSERT
        assert_eq!(String::from_utf8(body).expect("utf8 body"), expected);
    }

    #[test]
    fn with_annotation_preserves_missing_descriptor_size() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"config":{"digest":"sha256:cfg"},"layers":[{"digest":"sha256:layer"}]}"#;
        let expected = r#"{"annotations":{"dev.example.sizes":"{}"},"config":{"digest":"sha256:cfg"},"layers":[{"digest":"sha256:layer"}],"schemaVersion":2}"#;

        // ACT
        let (body, _) =
            with_annotation(manifest_json, "dev.example.sizes", "{}").expect("annotate manifest");

        // ASSERT
        assert_eq!(String::from_utf8(body).expect("utf8 body"), expected);
    }

    #[test]
    fn parse_rejects_null_annotations() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"annotations":null}"#;

        // ACT
        let result = parse(manifest_json);

        // ASSERT
        assert!(matches!(result, Err(OciError::Parse(_))));
    }

    #[test]
    fn with_annotation_serializes_typed_fields_and_preserves_extras() {
        // ARRANGE
        let manifest_json = r#"{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{"mediaType":"application/vnd.oci.image.config.v1+json","digest":"sha256:cfg","size":1},"layers":[{"mediaType":"application/vnd.oci.image.layer.v1.tar","digest":"sha256:layer","size":2,"urls":["https://example"],"annotations":{"keep":"yes"}}],"artifactType":"application/x","custom":true,"subject":{"digest":"sha256:subj","size":3}}"#;
        let expected = r#"{"annotations":{"dev.example.sizes":"{}"},"artifactType":"application/x","config":{"digest":"sha256:cfg","mediaType":"application/vnd.oci.image.config.v1+json","size":1},"custom":true,"layers":[{"annotations":{"keep":"yes"},"digest":"sha256:layer","mediaType":"application/vnd.oci.image.layer.v1.tar","size":2,"urls":["https://example"]}],"mediaType":"application/vnd.oci.image.manifest.v1+json","schemaVersion":2,"subject":{"digest":"sha256:subj","size":3}}"#;

        // ACT
        let (body, content_type) =
            with_annotation(manifest_json, "dev.example.sizes", "{}").expect("annotate manifest");

        // ASSERT
        assert_eq!(String::from_utf8(body).expect("utf8 body"), expected);
        assert_eq!(content_type, "application/vnd.oci.image.manifest.v1+json");
    }
}
