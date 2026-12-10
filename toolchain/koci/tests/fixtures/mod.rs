use core::error::Error;
use std::io::Error as IoError;

use flate2::Compression;
use flate2::write::GzEncoder;
use getrandom::SysRng;
use oci::arch;
use p384::ecdsa::SigningKey;
use p384::elliptic_curve::Generate as _;
use p384::elliptic_curve::pkcs8::{EncodePrivateKey as _, EncodePublicKey as _, LineEnding};
use serde_json::{Map, Value, json};
use tar::{Builder, EntryType, Header};

pub(crate) const SIG_ANNOTATION: &str = "dev.muak.sig";

pub(crate) const SIZES_ANNOTATION: &str = "dev.muak.sizes";

const GZIP_LAYER_MEDIA_TYPE: &str = "application/vnd.oci.image.layer.v1.tar+gzip";

pub(crate) const PLAIN_LAYER_MEDIA_TYPE: &str = "application/vnd.oci.image.layer.v1.tar";

const FIXTURE_ARCH: &str = "amd64";

pub(crate) struct TestKeys {
    pub(crate) private_key_pem: String,
    pub(crate) public_key_pem: String,
}

pub(crate) fn generate_test_keys() -> Result<TestKeys, Box<dyn Error>> {
    let key = SigningKey::try_generate_from_rng(&mut SysRng)
        .map_err(|_error| IoError::other("failed to generate ECDSA test key"))?;

    let private_key_pem = key
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|_error| IoError::other("failed to encode ECDSA test key"))?
        .to_string();
    let public_key_pem = key
        .verifying_key()
        .to_public_key_pem(LineEnding::LF)
        .map_err(|_error| IoError::other("failed to encode ECDSA test public key"))?;

    Ok(TestKeys {
        private_key_pem,
        public_key_pem,
    })
}

pub(crate) fn manifest_json(
    layer_digest: &str,
    layer_size: usize,
) -> Result<Vec<u8>, serde_json::Error> {
    manifest_json_for_arch(layer_digest, layer_size, FIXTURE_ARCH)
}

/// Build a manifest JSON whose config reports `architecture`.
pub(crate) fn manifest_json_for_arch(
    layer_digest: &str,
    layer_size: usize,
    architecture: &str,
) -> Result<Vec<u8>, serde_json::Error> {
    manifest_with_layers_and_annotations_json(
        &[(layer_digest, layer_size, GZIP_LAYER_MEDIA_TYPE)],
        &[],
        architecture,
    )
}

pub(crate) fn manifest_with_layers_json(
    layers: &[(&str, usize, &str)],
) -> Result<Vec<u8>, serde_json::Error> {
    manifest_with_layers_and_annotations_json(layers, &[], FIXTURE_ARCH)
}

/// Build a manifest JSON for a single gzip layer with pre-set annotations.
pub(crate) fn annotated_manifest_json(
    layer_digest: &str,
    layer_size: usize,
    annotations: &[(&str, &str)],
) -> Result<Vec<u8>, serde_json::Error> {
    annotated_manifest_json_for_arch(layer_digest, layer_size, annotations, FIXTURE_ARCH)
}

/// Build an annotated manifest JSON whose config reports `architecture`.
pub(crate) fn annotated_manifest_json_for_arch(
    layer_digest: &str,
    layer_size: usize,
    annotations: &[(&str, &str)],
    architecture: &str,
) -> Result<Vec<u8>, serde_json::Error> {
    manifest_with_layers_and_annotations_json(
        &[(layer_digest, layer_size, GZIP_LAYER_MEDIA_TYPE)],
        annotations,
        architecture,
    )
}

/// Image config blob for `architecture`, served for single-arch pull fixtures.
pub(crate) fn config_blob_for(architecture: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "architecture": architecture,
        "os": "linux",
    }))
    .expect("serialize config blob")
}

/// Digest of [`config_blob_for`], matching the bytes the mock registry serves.
pub(crate) fn config_digest_for(architecture: &str) -> String {
    format!(
        "sha256:{}",
        oci::digest::sha256_hex(&config_blob_for(architecture))
    )
}

/// Image config blob reporting [`FIXTURE_ARCH`].
pub(crate) fn config_blob() -> Vec<u8> {
    config_blob_for(FIXTURE_ARCH)
}

/// Digest of [`config_blob`].
pub(crate) fn config_digest() -> String {
    config_digest_for(FIXTURE_ARCH)
}

fn manifest_with_layers_and_annotations_json(
    layers: &[(&str, usize, &str)],
    annotations: &[(&str, &str)],
    architecture: &str,
) -> Result<Vec<u8>, serde_json::Error> {
    let mut manifest = json!({
        "schemaVersion": 2_i32,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "config": {
            "mediaType": "application/vnd.oci.image.config.v1+json",
            "digest": config_digest_for(architecture),
            "size": config_blob_for(architecture).len(),
        },
        "layers": layers.iter().map(|&(digest, size, media_type)| {
            json!({
                "mediaType": media_type,
                "digest": digest,
                "size": size,
            })
        }).collect::<Vec<_>>(),
    });

    if !annotations.is_empty() {
        let annotations_map = annotations
            .iter()
            .map(|&(key, value)| (key.to_owned(), Value::from(value)))
            .collect::<Map<String, Value>>();
        manifest
            .as_object_mut()
            .expect("manifest fixture must be a JSON object")
            .insert("annotations".to_owned(), Value::Object(annotations_map));
    }

    serde_json::to_vec(&manifest)
}

/// A plain, uncompressed tar archive holding one file.
pub(crate) fn plain_tar_layer(path: &str, bytes: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut archive = Builder::new(Vec::new());
    let mut header = Header::new_gnu();
    header.set_size(u64::try_from(bytes.len())?);
    header.set_mode(0o100_644);
    header.set_cksum();
    archive.append_data(&mut header, path, bytes)?;

    Ok(archive.into_inner()?)
}

pub(crate) fn minimal_manifest_json() -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "layers": [],
    }))
}

pub(crate) fn manifest_without_media_type_json() -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&json!({
        "schemaVersion": 2,
        "layers": [],
    }))
}

pub(crate) fn manifest_with_invalid_annotations_json() -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "annotations": [],
        "layers": [],
    }))
}

pub(crate) fn index_json(manifest_digests: &[&str]) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.index.v1+json",
        "manifests": manifest_digests.iter().map(|digest| {
            json!({
                "digest": digest,
                "platform": {
                    "architecture": arch::host().as_str(),
                    "os": "linux",
                }
            })
        }).collect::<Vec<_>>(),
    }))
}

pub(crate) fn index_for_arches_json(
    manifests: &[(&str, &str, &str)],
) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.index.v1+json",
        "manifests": manifests.iter().map(|&(digest, arch, os)| {
            json!({
                "digest": digest,
                "platform": {
                    "architecture": arch,
                    "os": os,
                }
            })
        }).collect::<Vec<_>>(),
    }))
}

pub(crate) fn layer_archive(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, Box<dyn Error>> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut archive = Builder::new(encoder);

    for &(path, bytes) in entries {
        let mut header = Header::new_gnu();
        header.set_size(u64::try_from(bytes.len())?);
        header.set_mode(0o644);
        header.set_cksum();
        archive.append_data(&mut header, path, bytes)?;
    }

    let encoder = archive.into_inner()?;
    Ok(encoder.finish()?)
}

/// A gzip layer holding one regular file, one symlink, and one hard link.
pub(crate) fn linked_layer_archive() -> Result<Vec<u8>, Box<dyn Error>> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut archive = Builder::new(encoder);

    let mut file = Header::new_gnu();
    file.set_size(5);
    file.set_mode(0o640);
    file.set_uid(1000);
    file.set_gid(1000);
    file.set_mtime(1234);
    file.set_cksum();
    archive.append_data(&mut file, "etc/motd", &b"hello"[..])?;

    let mut symlink = Header::new_gnu();
    symlink.set_entry_type(EntryType::Symlink);
    symlink.set_size(0);
    symlink.set_mode(0o777);
    archive.append_link(&mut symlink, "etc/resolv.conf", "/run/resolv.conf")?;

    let mut hard_link = Header::new_gnu();
    hard_link.set_entry_type(EntryType::Link);
    hard_link.set_size(0);
    hard_link.set_mode(0o644);
    archive.append_link(&mut hard_link, "etc/motd-link", "etc/motd")?;

    let encoder = archive.into_inner()?;

    Ok(encoder.finish()?)
}

/// A gzip layer holding a public directory with a file, a private directory,
/// a `run` directory with a regular file, and a fifo that cannot be
/// materialized without privileges.
pub(crate) fn structural_layer_archive() -> Result<Vec<u8>, Box<dyn Error>> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut archive = Builder::new(encoder);

    let mut public = Header::new_gnu();
    public.set_entry_type(EntryType::Directory);
    public.set_size(0);
    public.set_mode(0o1777);
    public.set_uid(1000);
    public.set_gid(1000);
    public.set_mtime(1234);
    public.set_cksum();
    archive.append_data(&mut public, "tmp", std::io::empty())?;

    let mut note = Header::new_gnu();
    note.set_size(7);
    note.set_mode(0o644);
    note.set_uid(1000);
    note.set_gid(1000);
    note.set_mtime(1234);
    note.set_cksum();
    archive.append_data(&mut note, "tmp/note", &b"inside\n"[..])?;

    let mut private = Header::new_gnu();
    private.set_entry_type(EntryType::Directory);
    private.set_size(0);
    private.set_mode(0o700);
    private.set_uid(1000);
    private.set_gid(1000);
    private.set_mtime(1234);
    private.set_cksum();
    archive.append_data(&mut private, "private", std::io::empty())?;

    let mut kept = Header::new_gnu();
    kept.set_size(5);
    kept.set_mode(0o644);
    kept.set_uid(1000);
    kept.set_gid(1000);
    kept.set_mtime(1234);
    kept.set_cksum();
    archive.append_data(&mut kept, "run/keep", &b"kept\n"[..])?;

    let mut fifo = Header::new_gnu();
    fifo.set_entry_type(EntryType::Fifo);
    fifo.set_size(0);
    fifo.set_mode(0o644);
    fifo.set_cksum();
    archive.append_data(&mut fifo, "run/fifo", std::io::empty())?;

    let encoder = archive.into_inner()?;

    Ok(encoder.finish()?)
}

#[must_use = "the test needs the digest to address the blob"]
pub(crate) fn sha256_digest(bytes: &[u8]) -> String {
    format!("sha256:{}", oci::digest::sha256_hex(bytes))
}
