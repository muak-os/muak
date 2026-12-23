//! Integration tests for koci OCI pulling, pushing, and signing.

#![cfg(feature = "cli")]

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod registry;
#[cfg(test)]
#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use core::time::Duration;
    use std::collections::HashMap;
    use std::io::Read as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::Command;
    use std::sync::Mutex;
    use std::time::SystemTime;

    use koci::error::KociError;
    use koci::progress::{Event, Noop, Phase, Reporter};
    use koci::pull::demux::Demux;
    use koci::pull::entries::{Kind, Meta};
    use koci::pull::{Strategy, cache, session};
    use koci::{annotations, copy, merge, pull, push, repack};
    use oci::arch::Arch;
    use oci::error::OciError;
    use oci_client::error::ClientError;
    use serde_json::Value;
    use tempfile::TempDir;

    use super::fixtures::*;
    use super::registry::resume::ResumeServer;
    use super::registry::{
        HttpResponse, MockRegistry, RecordedRequest, get, head, patch, post, put,
    };

    /// Serializes tests that reconfigure the process-wide cache directory.
    static CACHE_LOCK: Mutex<()> = Mutex::new(());

    #[derive(Debug, PartialEq)]
    struct CollectedFile {
        path: String,
        contents: Vec<u8>,
    }

    /// Progress observer counting per-layer scan and extraction passes.
    struct PassCounter {
        scanning: AtomicUsize,
        extracting: AtomicUsize,
    }

    impl PassCounter {
        fn new() -> Self {
            Self {
                scanning: AtomicUsize::new(0),
                extracting: AtomicUsize::new(0),
            }
        }

        fn scans(&self) -> usize {
            self.scanning.load(Ordering::Relaxed)
        }

        fn extractions(&self) -> usize {
            self.extracting.load(Ordering::Relaxed)
        }

        fn count(&self, phase: Phase) {
            match phase {
                Phase::Scan => self.scanning.fetch_add(1, Ordering::Relaxed),
                Phase::Extract => self.extracting.fetch_add(1, Ordering::Relaxed),
                Phase::Download | Phase::CopyBlobs | Phase::Upload | Phase::RepackPlatforms => 0,
            };
        }
    }

    impl Reporter for PassCounter {
        fn report(&self, event: Event<'_>) {
            match event {
                Event::Progress { phase, .. } => self.count(phase),
                Event::Started { .. }
                | Event::Resolved { .. }
                | Event::Collected { .. }
                | Event::Packed { .. }
                | Event::IndexFetched { .. }
                | Event::PhaseStarted { .. }
                | Event::PhaseCompleted { .. }
                | Event::Bytes { .. }
                | Event::ItemQueued { .. }
                | Event::ItemSkipped { .. }
                | Event::ItemDone { .. }
                | Event::ManifestPushed { .. }
                | Event::Verified { .. }
                | Event::Note { .. }
                | Event::Done { .. } => (),
            }
        }
    }

    fn required_request(registry: &MockRegistry, method: &str, path: &str) -> RecordedRequest {
        match registry
            .request(method, path)
            .expect("read mock registry request log")
        {
            Some(request) => request,
            None => panic!("missing {method} request for {path}"),
        }
    }

    fn koci_bin() -> &'static Path {
        Path::new(env!("CARGO_BIN_EXE_koci"))
    }

    fn oversized_layer() -> Vec<u8> {
        b"chunked-blob"
            .iter()
            .copied()
            .cycle()
            .take(2 * 1024 * 1024 * 3 + 4096)
            .collect()
    }

    fn collect_files(reference: &str, arch: Arch) -> Vec<CollectedFile> {
        let mut files = Vec::new();
        pull::files(reference, &arch, None, Strategy::Network, &Noop, |entry| {
            let path = entry.path.to_owned();
            let mut contents = Vec::new();
            entry.reader.read_to_end(&mut contents)?;
            files.push(CollectedFile { path, contents });
            Ok(())
        })
        .expect("stream files should succeed");
        files
    }

    fn collect_session_files(session: &session::Session) -> Vec<CollectedFile> {
        let mut files = Vec::new();
        session
            .walk(&Noop, |entry| {
                let path = entry.path.to_owned();
                let mut contents = Vec::new();
                entry.reader.read_to_end(&mut contents)?;
                files.push(CollectedFile { path, contents });
                Ok(())
            })
            .expect("walk session should succeed");
        files
    }

    fn expect_stream_error(reference: &str) -> KociError {
        pull::files(
            reference,
            &Arch::Amd64,
            None,
            Strategy::Network,
            &Noop,
            |_entry| Ok(()),
        )
        .expect_err("stream should fail")
    }

    fn expect_sign_error(reference: &str, private_key_pem: &str) -> KociError {
        annotations::sign(reference, private_key_pem, SIG_ANNOTATION).expect_err("sign should fail")
    }

    fn assert_signed_manifest_has_signature(registry: &MockRegistry, path: &str) {
        let request = required_request(registry, "PUT", path);
        let manifest: Value =
            serde_json::from_slice(&request.body).expect("parse signed manifest body");
        let signature = manifest
            .get("annotations")
            .and_then(|annotations| annotations.get("dev.muak.sig"))
            .and_then(Value::as_str);
        assert!(
            signature.is_some(),
            "signed manifest must include the signature annotation"
        );
    }

    fn assert_signed_manifests_have_signatures(registry: &MockRegistry, paths: &[String]) {
        for path in paths {
            assert_signed_manifest_has_signature(registry, path);
        }
    }

    fn assert_descriptor_matches_upload(descriptor: &Value, upload: &RecordedRequest) {
        let digest = upload
            .path
            .split("?digest=")
            .nth(1)
            .expect("digest query parameter");
        assert_eq!(
            descriptor.get("digest").and_then(Value::as_str),
            Some(digest)
        );
        assert_eq!(
            descriptor.get("size").and_then(Value::as_u64),
            Some(u64::try_from(upload.body.len()).expect("size fits u64"))
        );
    }

    fn archived_paths(bytes: &[u8]) -> Vec<String> {
        let stream = flate2::read::MultiGzDecoder::new(bytes);
        let mut archive = tar::Archive::new(stream);
        let entries: Vec<_> = archive
            .entries()
            .expect("iterate layer entries")
            .filter_map(Result::ok)
            .collect();
        entries
            .iter()
            .filter(|entry| entry.header().entry_type().is_file())
            .map(|entry| {
                entry
                    .path()
                    .expect("entry path")
                    .to_string_lossy()
                    .to_string()
            })
            .collect()
    }

    fn serve_structural_layer() -> MockRegistry {
        let layer = structural_layer_archive().expect("build structural layer archive");
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json(&layer_digest, layer.len()).expect("build manifest json");
        MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry")
    }

    fn assert_structural_tree(root: &Path) {
        let public = root.join("tmp");
        let private = root.join("private");
        let public_meta = std::fs::symlink_metadata(&public).expect("stat public dir");
        assert!(public_meta.is_dir(), "tmp must be a directory");
        assert_eq!(public_meta.permissions().mode() & 0o7777, 0o1777);
        let private_meta = std::fs::symlink_metadata(&private).expect("stat private dir");
        assert!(private_meta.is_dir(), "private must be a directory");
        assert_eq!(private_meta.permissions().mode() & 0o7777, 0o700);
        assert_eq!(
            std::fs::read(public.join("note")).expect("read note"),
            b"inside\n"
        );
        assert_eq!(
            std::fs::read(root.join("run/keep")).expect("read run/keep"),
            b"kept\n"
        );
        assert!(
            std::fs::symlink_metadata(root.join("run/fifo")).is_err(),
            "fifo must not be materialized"
        );
    }

    #[test]
    fn stream_files_yields_files_from_single_layer() {
        // ARRANGE
        let layer = layer_archive(&[
            ("etc/motd", b"hello from koci\n"),
            ("usr/share/koci/message.txt", b"integration test\n"),
        ])
        .expect("build layer archive");
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json(&layer_digest, layer.len()).expect("build manifest json");

        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let counter = PassCounter::new();
        let mut files = Vec::new();
        pull::files(
            &registry.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
            &counter,
            |entry| {
                let path = entry.path.to_owned();
                let mut contents = Vec::new();
                entry.reader.read_to_end(&mut contents)?;
                files.push(CollectedFile { path, contents });
                Ok(())
            },
        )
        .expect("stream files should succeed");

        // ASSERT
        assert_eq!(
            counter.scans(),
            0,
            "single-layer pulls must not scan for whiteouts"
        );
        assert_eq!(
            counter.extractions(),
            1,
            "single-layer pulls must decompress the layer exactly once"
        );
        assert_eq!(files.len(), 2);
        assert_eq!(files.first().unwrap().path, "etc/motd");
        assert_eq!(&files.first().unwrap().contents, b"hello from koci\n");
        assert_eq!(files[1].path, "usr/share/koci/message.txt");
        assert_eq!(&files[1].contents, b"integration test\n");
    }

    #[test]
    fn stream_files_carries_symlinks_hard_links_and_metadata() {
        // ARRANGE
        let layer = linked_layer_archive().expect("build linked layer archive");
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json(&layer_digest, layer.len()).expect("build manifest json");
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");
        let mut entries = Vec::new();

        // ACT
        pull::files(
            &registry.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
            &Noop,
            |mut entry| {
                entries.push((
                    entry.path.to_owned(),
                    entry.kind,
                    entry.link.map(str::to_owned),
                    entry.meta,
                ));
                std::io::copy(&mut entry.reader, &mut std::io::sink())?;

                Ok(())
            },
        )
        .expect("stream files should succeed");

        // ASSERT
        assert_eq!(
            entries,
            vec![
                (
                    "etc/motd".to_owned(),
                    Kind::File,
                    None,
                    Meta {
                        mode: 0o640,
                        uid: 1000,
                        gid: 1000,
                        mtime: 1234,
                    },
                ),
                (
                    "etc/resolv.conf".to_owned(),
                    Kind::Symlink,
                    Some("/run/resolv.conf".to_owned()),
                    Meta {
                        mode: 0o777,
                        ..Meta::default()
                    },
                ),
                (
                    "etc/motd-link".to_owned(),
                    Kind::HardLink,
                    Some("etc/motd".to_owned()),
                    Meta {
                        mode: 0o644,
                        ..Meta::default()
                    },
                ),
            ]
        );
    }

    #[test]
    fn stream_files_extracts_directories_and_skips_special_files() {
        // ARRANGE
        let registry = serve_structural_layer();
        let workspace = TempDir::new().expect("create temp dir");
        let mut tree = pull::extract::Tree::new(workspace.path());

        // ACT
        let resolution = pull::files(
            &registry.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
            &Noop,
            |entry| tree.write(entry),
        )
        .expect("extract files should succeed");
        tree.finish().expect("finish tree");

        // ASSERT
        assert_eq!(resolution.layers, 1);
        assert_structural_tree(workspace.path());
    }

    #[test]
    fn stream_files_selects_requested_platform() {
        // ARRANGE
        let layer = layer_archive(&[("etc/platform", b"selected requested manifest\n")])
            .expect("build layer archive");
        let layer_digest = sha256_digest(&layer);
        let selected_manifest_digest =
            "sha256:2222222222222222222222222222222222222222222222222222222222222222";
        let fallback_manifest_digest =
            "sha256:3333333333333333333333333333333333333333333333333333333333333333";

        let index = index_for_arches_json(&[
            (fallback_manifest_digest, "amd64", "linux"),
            (selected_manifest_digest, "arm64", "linux"),
        ])
        .expect("build index json");
        let selected_manifest =
            manifest_json(&layer_digest, layer.len()).expect("build manifest json");
        let fallback_manifest = manifest_json(
            "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            1,
        )
        .expect("build fallback manifest json");

        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::index(index)),
            get(
                format!("/v2/repo/manifests/{selected_manifest_digest}"),
                HttpResponse::json(selected_manifest),
            ),
            get(
                format!("/v2/repo/manifests/{fallback_manifest_digest}"),
                HttpResponse::json(fallback_manifest),
            ),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let files = collect_files(&registry.reference("repo", "test"), Arch::Arm64);

        // ASSERT
        assert_eq!(files.len(), 1);
        assert_eq!(
            &files.first().unwrap().contents,
            b"selected requested manifest\n"
        );
    }

    #[test]
    fn stream_files_rejects_missing_platform() {
        // ARRANGE
        let index = index_for_arches_json(&[(
            "sha256:3333333333333333333333333333333333333333333333333333333333333333",
            "amd64",
            "windows",
        )])
        .expect("build index json");
        let registry = MockRegistry::start(HashMap::from([get(
            "/v2/repo/manifests/test",
            HttpResponse::index(index),
        )]))
        .expect("start mock registry");

        // ACT
        let error = pull::files(
            &registry.reference("repo", "test"),
            &Arch::Arm64,
            None,
            Strategy::Network,
            &Noop,
            |_entry| Ok(()),
        )
        .expect_err("stream should fail");

        // ASSERT
        assert!(matches!(error, KociError::Oci(OciError::InvalidFormat(_))));
    }

    #[test]
    fn stream_files_rejects_manifest_of_the_wrong_platform() {
        // ARRANGE
        let layer = layer_archive(&[("etc/arch", b"amd64 only\n")]).expect("build layer");
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json_for_arch(&layer_digest, layer.len(), "amd64")
            .expect("build manifest json");
        let registry = MockRegistry::start(HashMap::from([get(
            "/v2/repo/manifests/test",
            HttpResponse::json(manifest),
        )]))
        .expect("start mock registry");

        // ACT
        let error = pull::files(
            &registry.reference("repo", "test"),
            &Arch::Arm64,
            None,
            Strategy::Network,
            &Noop,
            |_entry| Ok(()),
        )
        .expect_err("wrong-platform manifest must fail");

        // ASSERT
        assert!(error.to_string().contains("linux/amd64"));
        assert!(error.to_string().contains("linux/arm64"));
    }

    #[test]
    fn stream_files_supports_digest_reference() {
        // ARRANGE
        let layer = layer_archive(&[("etc/digest", b"pulled by digest\n")]).expect("build layer");
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json(&layer_digest, layer.len()).expect("build manifest json");
        let manifest_digest = sha256_digest(&manifest);

        let registry = MockRegistry::start(HashMap::from([
            get(
                format!("/v2/repo/manifests/{manifest_digest}"),
                HttpResponse::json(manifest),
            ),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let files = collect_files(
            &registry.digest_reference("repo", &manifest_digest),
            Arch::Amd64,
        );

        // ASSERT
        assert_eq!(files.len(), 1);
        assert_eq!(&files.first().unwrap().contents, b"pulled by digest\n");
        let request = required_request(
            &registry,
            "GET",
            &format!("/v2/repo/manifests/{manifest_digest}"),
        );
        assert_eq!(
            request.path,
            format!("/v2/repo/manifests/{manifest_digest}")
        );
    }

    #[test]
    fn stream_files_rejects_blob_digest_mismatch() {
        // ARRANGE
        let layer =
            layer_archive(&[("etc/invalid", b"digest mismatch\n")]).expect("build layer archive");
        let manifest = manifest_json(
            "sha256:0000000000000000000000000000000000000000000000000000000000000000",
            layer.len(),
        )
        .expect("build manifest json");

        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::json(manifest)),
            get(
                "/v2/repo/blobs/sha256:0000000000000000000000000000000000000000000000000000000000000000",
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let error = expect_stream_error(&registry.reference("repo", "test"));

        // ASSERT
        assert!(matches!(
            error,
            KociError::Oci(OciError::DigestMismatch { .. })
        ));
    }

    #[test]
    fn sign_signs_index_and_platform_manifests() {
        // ARRANGE
        let keys = generate_test_keys().expect("generate test keys");
        let top_level_path = "/v2/repo/manifests/test";
        let first_platform_digest =
            "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let second_platform_digest =
            "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

        let registry = MockRegistry::start(HashMap::from([
            get(
                top_level_path,
                HttpResponse::index(
                    index_json(&[first_platform_digest, second_platform_digest])
                        .expect("build index json"),
                ),
            ),
            get(
                format!("/v2/repo/manifests/{first_platform_digest}"),
                HttpResponse::json(minimal_manifest_json().expect("build manifest json")),
            ),
            get(
                format!("/v2/repo/manifests/{second_platform_digest}"),
                HttpResponse::json(minimal_manifest_json().expect("build manifest json")),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        annotations::sign(
            &registry.reference("repo", "test"),
            &keys.private_key_pem,
            SIG_ANNOTATION,
        )
        .expect("sign image");

        // ASSERT
        let puts = registry.puts().expect("read mock registry request log");

        let index_put = puts
            .iter()
            .find(|request| request.path == top_level_path)
            .expect("signed index pushed under its tag");
        let index: Value = serde_json::from_slice(&index_put.body).expect("parse signed index");
        assert!(
            index
                .get("annotations")
                .is_some_and(|annotations| annotations.get(SIG_ANNOTATION).is_some()),
            "signed index must include the signature annotation",
        );
        let digests: Vec<&str> = index
            .get("manifests")
            .and_then(Value::as_array)
            .expect("index manifests array")
            .iter()
            .map(|entry| {
                entry
                    .get("digest")
                    .and_then(Value::as_str)
                    .expect("entry digest")
            })
            .collect();
        assert_ne!(digests, Vec::<&str>::new());
        assert!(
            !digests
                .iter()
                .any(|digest| *digest == first_platform_digest || *digest == second_platform_digest),
            "index must reference the NEW digests of the signed platform manifests",
        );
        assert!(
            index
                .get("manifests")
                .and_then(Value::as_array)
                .expect("index manifests array")
                .iter()
                .all(|entry| entry.get("mediaType").is_none()),
            "signing must leave index descriptor media types untouched",
        );

        let signed_paths: Vec<String> = digests
            .iter()
            .map(|digest| format!("/v2/repo/manifests/{digest}"))
            .collect();
        assert_signed_manifests_have_signatures(&registry, &signed_paths);
    }

    #[test]
    fn sign_uses_default_manifest_content_type_when_media_type_is_missing() {
        // ARRANGE
        let keys = generate_test_keys().expect("generate test keys");
        let path = "/v2/repo/manifests/test";
        let registry = MockRegistry::start(HashMap::from([
            get(
                path,
                HttpResponse::json(
                    manifest_without_media_type_json().expect("build manifest json"),
                ),
            ),
            put(path, HttpResponse::ok()),
        ]))
        .expect("start mock registry");

        // ACT
        annotations::sign(
            &registry.reference("repo", "test"),
            &keys.private_key_pem,
            SIG_ANNOTATION,
        )
        .expect("sign image");

        // ASSERT
        let request = required_request(&registry, "PUT", path);

        assert_eq!(
            request.headers.get("content-type").map(String::as_str),
            Some("application/vnd.oci.image.manifest.v1+json")
        );
    }

    #[test]
    fn sign_signs_single_manifest_in_registry() {
        // ARRANGE
        let keys = generate_test_keys().expect("generate test keys");
        let path = "/v2/repo/manifests/test";
        let registry = MockRegistry::start(HashMap::from([
            get(
                path,
                HttpResponse::json(minimal_manifest_json().expect("build manifest json")),
            ),
            put(path, HttpResponse::ok()),
        ]))
        .expect("start mock registry");

        // ACT
        annotations::sign(
            &registry.reference("repo", "test"),
            &keys.private_key_pem,
            SIG_ANNOTATION,
        )
        .expect("sign image");

        // ASSERT
        let request = required_request(&registry, "PUT", path);
        let manifest: Value =
            serde_json::from_slice(&request.body).expect("parse signed manifest body");
        assert!(
            manifest
                .get("annotations")
                .and_then(|annotations| annotations.get("dev.muak.sig"))
                .and_then(Value::as_str)
                .is_some()
        );
    }

    #[test]
    fn push_uploads_scratch_image_with_blobs_and_manifest() {
        // ARRANGE
        let workspace = TempDir::new().expect("create temp dir");
        let source = workspace.path().join("catalog.toml");
        std::fs::write(&source, b"api_version = 1\n").expect("write test file");
        let registry = MockRegistry::start(HashMap::from([
            post(
                "/v2/repo/blobs/uploads/",
                HttpResponse::accepted("/v2/repo/blobs/uploads/u1"),
            ),
            put("/v2/repo/manifests/v1", HttpResponse::ok()),
        ]))
        .expect("start mock registry");
        let entry = push::Entry {
            path: "catalog.toml".to_owned(),
            source,
        };

        // ACT
        let pushed = push::files(
            &registry.reference("repo", "v1"),
            &[],
            &Arch::Amd64,
            core::slice::from_ref(&entry),
            &Noop,
        )
        .expect("push should succeed");

        // ASSERT
        let puts = registry.puts().expect("read puts");
        let blob_uploads: Vec<&RecordedRequest> = puts
            .iter()
            .filter(|request| {
                request
                    .path
                    .starts_with("/v2/repo/blobs/uploads/u1?digest=")
            })
            .collect();
        assert_eq!(blob_uploads.len(), 2);
        let config_upload = blob_uploads.first().copied().expect("config blob upload");
        let layer_upload = blob_uploads.get(1).copied().expect("layer blob upload");

        let manifest = required_request(&registry, "PUT", "/v2/repo/manifests/v1");
        assert_eq!(pushed.digest, sha256_digest(&manifest.body));

        let parsed: Value = serde_json::from_slice(&manifest.body).expect("parse manifest");
        assert_eq!(
            parsed.get("mediaType").and_then(Value::as_str),
            Some("application/vnd.oci.image.manifest.v1+json")
        );

        let config = parsed.get("config").expect("config descriptor");
        assert_descriptor_matches_upload(config, config_upload);
        let layer = parsed
            .get("layers")
            .and_then(Value::as_array)
            .and_then(|layers| layers.first())
            .expect("layer descriptor");
        assert_descriptor_matches_upload(layer, layer_upload);

        let config_json: Value =
            serde_json::from_slice(&config_upload.body).expect("parse config json");
        let diff_id = config_json
            .get("rootfs")
            .and_then(|rootfs| rootfs.get("diff_ids"))
            .and_then(Value::as_array)
            .and_then(|diff_ids| diff_ids.first())
            .and_then(Value::as_str)
            .expect("config diff id");
        let mut decompressed = Vec::new();
        flate2::read::MultiGzDecoder::new(layer_upload.body.as_slice())
            .read_to_end(&mut decompressed)
            .expect("gunzip layer");
        assert_eq!(diff_id, sha256_digest(&decompressed));

        let layer_names = archived_paths(&layer_upload.body);
        assert_eq!(
            layer_names,
            vec![".no.prefetch.landmark", "catalog.toml", "stargz.index.json"]
        );
    }

    #[test]
    fn repack_rewrites_a_published_image_in_place() {
        // ARRANGE
        let layer = layer_archive(&[("etc/hostname", b"muak")]).expect("build layer");
        let layer_digest = sha256_digest(&layer);
        let config = serde_json::to_vec(&serde_json::json!({
            "architecture": "amd64",
            "os": "linux",
            "config": {"Labels": {"org.opencontainers.image.title": "installer"}},
            "rootfs": {"type": "layers", "diff_ids": [sha256_digest(b"original")]},
        }))
        .expect("config json");
        let config_digest = sha256_digest(&config);
        let manifest = serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 2_i32,
            "mediaType": "application/vnd.oci.image.manifest.v1+json",
            "config": {
                "mediaType": "application/vnd.oci.image.config.v1+json",
                "digest": config_digest,
                "size": config.len(),
            },
            "layers": [{
                "mediaType": "application/vnd.oci.image.layer.v1.tar+gzip",
                "digest": layer_digest,
                "size": layer.len(),
            }],
        }))
        .expect("manifest json");
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/v1", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{config_digest}"),
                HttpResponse::octet_stream(config),
            ),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
            post(
                "/v2/repo/blobs/uploads/",
                HttpResponse::accepted("/v2/repo/blobs/uploads/u1"),
            ),
            put("/v2/repo/manifests/v1", HttpResponse::ok()),
        ]))
        .expect("start mock registry");

        // ACT
        let digest = repack::run(&registry.reference("repo", "v1"), &[], &Noop)
            .expect("repack should succeed");

        // ASSERT
        let uploaded = required_request(&registry, "PUT", "/v2/repo/manifests/v1");
        assert_eq!(digest, sha256_digest(&uploaded.body));
        let parsed: Value = serde_json::from_slice(&uploaded.body).expect("parse manifest");
        let config_after = parsed
            .get("config")
            .and_then(|config| config.get("digest"))
            .and_then(Value::as_str)
            .expect("config digest");
        assert_ne!(
            config_after, config_digest,
            "the config digest must change when diff ids are rewritten"
        );
        let layer = parsed
            .get("layers")
            .and_then(Value::as_array)
            .and_then(|layers| layers.first())
            .expect("layer descriptor");
        assert!(
            layer
                .get("annotations")
                .and_then(|annotations| {
                    annotations.get("containerd.io/snapshot/stargz/toc.digest")
                })
                .is_some(),
            "repacked layer must carry a TOC annotation"
        );
    }

    #[test]
    fn repack_rewrites_every_platform_of_an_index() {
        // ARRANGE
        let layer = layer_archive(&[("etc/hostname", b"muak")]).expect("build layer");
        let layer_digest = sha256_digest(&layer);
        let config = serde_json::to_vec(&serde_json::json!({
            "architecture": "amd64",
            "os": "linux",
            "rootfs": {"type": "layers", "diff_ids": [sha256_digest(b"original")]},
        }))
        .expect("config json");
        let config_digest = sha256_digest(&config);
        let platform = serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 2_i32,
            "mediaType": "application/vnd.oci.image.manifest.v1+json",
            "config": {
                "mediaType": "application/vnd.oci.image.config.v1+json",
                "digest": config_digest,
                "size": config.len(),
            },
            "layers": [{
                "mediaType": "application/vnd.oci.image.layer.v1.tar+gzip",
                "digest": layer_digest,
                "size": layer.len(),
            }],
        }))
        .expect("platform manifest json");
        let platform_digest = sha256_digest(&platform);
        let index = serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 2_i32,
            "mediaType": "application/vnd.oci.image.index.v1+json",
            "manifests": [{
                "mediaType": "application/vnd.oci.image.manifest.v1+json",
                "digest": platform_digest,
                "size": platform.len(),
                "platform": {"architecture": "amd64", "os": "linux"},
            }],
        }))
        .expect("index json");
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/v1", HttpResponse::index(index)),
            get(
                format!("/v2/repo/manifests/{platform_digest}"),
                HttpResponse::json(platform),
            ),
            get(
                format!("/v2/repo/blobs/{config_digest}"),
                HttpResponse::octet_stream(config),
            ),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
            post(
                "/v2/repo/blobs/uploads/",
                HttpResponse::accepted("/v2/repo/blobs/uploads/u1"),
            ),
            put("/v2/repo/manifests/v1", HttpResponse::ok()),
        ]))
        .expect("start mock registry");

        // ACT
        repack::run(&registry.reference("repo", "v1"), &[], &Noop).expect("repack should succeed");

        // ASSERT
        let index_put = required_request(&registry, "PUT", "/v2/repo/manifests/v1");
        let published: Value = serde_json::from_slice(&index_put.body).expect("parse index");
        let line = published
            .get("manifests")
            .and_then(Value::as_array)
            .and_then(|lines| lines.first())
            .expect("index line");
        let repacked_digest = line
            .get("digest")
            .and_then(Value::as_str)
            .expect("index line digest");
        assert_ne!(
            repacked_digest, platform_digest,
            "index must point at the repacked platform"
        );

        let platform_put = registry
            .puts()
            .expect("read puts")
            .into_iter()
            .find(|request| request.path.starts_with("/v2/repo/manifests/sha256:"))
            .expect("repacked platform manifest upload");
        let platform: Value =
            serde_json::from_slice(&platform_put.body).expect("parse platform manifest");
        assert!(
            platform
                .get("layers")
                .and_then(Value::as_array)
                .and_then(|layers| layers.first())
                .and_then(|layer| layer.get("annotations"))
                .and_then(|annotations| {
                    annotations.get("containerd.io/snapshot/stargz/toc.digest")
                })
                .is_some(),
            "repacked platform layer must carry a TOC annotation"
        );
    }

    #[test]
    fn push_skips_blobs_the_registry_already_has() {
        // ARRANGE
        let workspace = TempDir::new().expect("create temp dir");
        let source = workspace.path().join("catalog.toml");
        std::fs::write(&source, b"api_version = 1\n").expect("write test file");
        let entry = push::Entry {
            path: "catalog.toml".to_owned(),
            source,
        };
        let first = MockRegistry::start(HashMap::from([
            post(
                "/v2/repo/blobs/uploads/",
                HttpResponse::accepted("/v2/repo/blobs/uploads/u1"),
            ),
            put("/v2/repo/manifests/v1", HttpResponse::ok()),
        ]))
        .expect("start first mock registry");
        push::files(
            &first.reference("repo", "v1"),
            &[],
            &Arch::Amd64,
            core::slice::from_ref(&entry),
            &Noop,
        )
        .expect("first push should succeed");

        let existing = first
            .puts()
            .expect("read puts")
            .iter()
            .filter_map(|request| request.path.split("?digest=").nth(1))
            .map(|digest| head(format!("/v2/repo/blobs/{digest}"), HttpResponse::ok()))
            .collect::<Vec<_>>();
        let second =
            MockRegistry::start(existing.into_iter().collect()).expect("start second registry");

        // ACT
        let pushed = push::files(
            &second.reference("repo", "v1"),
            &[],
            &Arch::Amd64,
            core::slice::from_ref(&entry),
            &Noop,
        )
        .expect("re-push should succeed");

        // ASSERT
        assert!(
            second
                .request("POST", "/v2/repo/blobs/uploads/")
                .expect("read requests")
                .is_none()
        );
        let puts = second.puts().expect("read puts");
        assert_eq!(puts.len(), 1);
        assert_eq!(
            sha256_digest(&puts.first().expect("manifest put").body),
            pushed.digest
        );
    }

    #[test]
    fn merge_creates_multi_arch_index_from_per_arch_manifests() {
        // ARRANGE
        let amd64_manifest = manifest_json("sha256:aaa", 1).expect("build amd64 manifest");
        let arm64_manifest = manifest_json("sha256:bbb", 2).expect("build arm64 manifest");
        let registry = MockRegistry::start(HashMap::from([
            get(
                "/v2/repo/manifests/v1-amd64",
                HttpResponse::json(amd64_manifest.clone()),
            ),
            get(
                "/v2/repo/manifests/v1-arm64",
                HttpResponse::json(arm64_manifest.clone()),
            ),
            put("/v2/repo/manifests/v1", HttpResponse::ok()),
            put("/v2/repo/manifests/latest", HttpResponse::ok()),
        ]))
        .expect("start mock registry");
        let sources = vec![
            merge::Source {
                arch: Arch::Amd64,
                reference: "v1-amd64".to_owned(),
            },
            merge::Source {
                arch: Arch::Arm64,
                reference: "v1-arm64".to_owned(),
            },
        ];

        // ACT
        merge::index(
            &registry.reference("repo", "v1"),
            &["v1".to_owned(), "latest".to_owned()],
            &sources,
        )
        .expect("merge should succeed");

        // ASSERT
        for tag in ["v1", "latest"] {
            let request = required_request(&registry, "PUT", &format!("/v2/repo/manifests/{tag}"));
            let index: Value = serde_json::from_slice(&request.body).expect("parse index body");
            assert_eq!(index.get("schemaVersion").and_then(Value::as_u64), Some(2));
            assert_eq!(
                index.get("mediaType").and_then(Value::as_str),
                Some("application/vnd.oci.image.index.v1+json")
            );

            let manifests = index
                .get("manifests")
                .and_then(Value::as_array)
                .expect("manifests array");
            assert_eq!(manifests.len(), 2);

            let amd64_descriptor = manifests.first().expect("amd64 descriptor");
            assert_eq!(
                amd64_descriptor
                    .get("platform")
                    .and_then(|platform| platform.get("architecture"))
                    .and_then(Value::as_str),
                Some("amd64")
            );
            assert_eq!(
                amd64_descriptor.get("digest").and_then(Value::as_str),
                Some(sha256_digest(&amd64_manifest).as_str()),
            );
            assert_eq!(
                amd64_descriptor.get("size").and_then(Value::as_u64),
                Some(u64::try_from(amd64_manifest.len()).expect("size fits u64"))
            );

            let arm64_descriptor = manifests.get(1).expect("arm64 descriptor");
            assert_eq!(
                arm64_descriptor
                    .get("platform")
                    .and_then(|platform| platform.get("architecture"))
                    .and_then(Value::as_str),
                Some("arm64")
            );
            assert_eq!(
                arm64_descriptor.get("digest").and_then(Value::as_str),
                Some(sha256_digest(&arm64_manifest).as_str()),
            );
            assert_eq!(
                arm64_descriptor.get("size").and_then(Value::as_u64),
                Some(u64::try_from(arm64_manifest.len()).expect("size fits u64"))
            );
        }
    }

    #[test]
    fn merge_rejects_duplicate_platforms_before_network() {
        // ARRANGE
        let sources = vec![
            merge::Source {
                arch: Arch::Amd64,
                reference: "v1-amd64".to_owned(),
            },
            merge::Source {
                arch: Arch::Amd64,
                reference: "v1-amd64-copy".to_owned(),
            },
        ];

        // ACT
        let error = merge::index("127.0.0.1:9/repo:v1", &["v1".to_owned()], &sources)
            .expect_err("duplicate platforms should fail");

        // ASSERT
        assert!(matches!(error, KociError::MergeError(_)));
    }

    #[test]
    fn sign_rejects_invalid_private_key_before_network() {
        // ARRANGE / ACT
        let error = expect_sign_error("127.0.0.1:9/repo:test", "not a pem file");

        // ASSERT
        assert!(matches!(error, KociError::SignatureVerificationFailed(_)));
    }

    #[test]
    fn sign_rejects_invalid_private_key_base64_before_network() {
        // ARRANGE
        let private_key_pem = "-----BEGIN PRIVATE KEY-----\n!!!\n-----END PRIVATE KEY-----\n";

        // ACT
        let error = expect_sign_error("127.0.0.1:9/repo:test", private_key_pem);

        // ASSERT
        assert!(matches!(error, KociError::SignatureVerificationFailed(_)));
        assert!(
            error
                .to_string()
                .contains("Failed to parse ECDSA P-384 private key")
        );
    }

    #[test]
    fn sign_rejects_invalid_private_key_pkcs8_before_network() {
        // ARRANGE
        let private_key_pem =
            "-----BEGIN PRIVATE KEY-----\nAAECAwQFBgc=\n-----END PRIVATE KEY-----\n";

        // ACT
        let error = expect_sign_error("127.0.0.1:9/repo:test", private_key_pem);

        // ASSERT
        assert!(matches!(error, KociError::SignatureVerificationFailed(_)));
        assert!(
            error
                .to_string()
                .contains("Failed to parse ECDSA P-384 private key")
        );
    }

    #[test]
    fn sign_rejects_non_object_manifest_annotations() {
        // ARRANGE
        let keys = generate_test_keys().expect("generate test keys");
        let registry = MockRegistry::start(HashMap::from([
            get(
                "/v2/repo/manifests/test",
                HttpResponse::json(
                    manifest_with_invalid_annotations_json().expect("build manifest json"),
                ),
            ),
            put("/v2/repo/manifests/test", HttpResponse::ok()),
        ]))
        .expect("start mock registry");

        // ACT
        let error = expect_sign_error(&registry.reference("repo", "test"), &keys.private_key_pem);

        // ASSERT
        assert!(matches!(error, KociError::Oci(OciError::Parse(_))));
    }

    #[test]
    fn cli_pull_extracts_signed_image_with_pub_key() {
        // ARRANGE
        let keys = generate_test_keys().expect("generate test keys");
        let workspace = TempDir::new().expect("create temp dir");
        let output_dir = workspace.path().join("out");
        let key_path = workspace.path().join("koci.key.pem");
        std::fs::write(&key_path, &keys.private_key_pem).expect("write private key");
        let pub_key_path = workspace.path().join("koci.pub.pem");
        std::fs::write(&pub_key_path, &keys.public_key_pem).expect("write public key");

        let layer =
            layer_archive(&[("etc/cli", b"pulled from cli\n")]).expect("build layer archive");
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json(&layer_digest, layer.len()).expect("build manifest json");
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
            put("/v2/repo/manifests/test", HttpResponse::ok()),
        ]))
        .expect("start mock registry");

        annotations::sign(
            &registry.reference("repo", "test"),
            &keys.private_key_pem,
            SIG_ANNOTATION,
        )
        .expect("sign image");

        // ACT
        let output = Command::new(koci_bin())
            .arg("pull")
            .arg("--image")
            .arg(registry.reference("repo", "test"))
            .arg("--output")
            .arg(&output_dir)
            .arg("--pub-key")
            .arg(&pub_key_path)
            .arg("--sig-annotation")
            .arg("dev.muak.sig")
            .output()
            .expect("run koci pull");

        // ASSERT
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("Pulled 1 layers"), "stdout: {stdout}");
        assert!(stdout.contains("Digest: sha256:"), "stdout: {stdout}");
        assert_eq!(
            std::fs::read_to_string(output_dir.join("etc/cli")).expect("read extracted file"),
            "pulled from cli\n"
        );

        let quiet = Command::new(koci_bin())
            .arg("pull")
            .arg("--image")
            .arg(registry.reference("repo", "test"))
            .arg("--output")
            .arg(&output_dir)
            .arg("--pub-key")
            .arg(&pub_key_path)
            .arg("--sig-annotation")
            .arg("dev.muak.sig")
            .arg("--quiet")
            .output()
            .expect("run quiet koci pull");

        // ASSERT
        assert!(
            quiet.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&quiet.stderr)
        );
        assert!(
            quiet.stdout.is_empty(),
            "stdout: {}",
            String::from_utf8_lossy(&quiet.stdout)
        );
        let quiet_stderr = String::from_utf8_lossy(&quiet.stderr);
        assert!(
            !quiet_stderr.contains("Downloading"),
            "stderr: {quiet_stderr}"
        );
        assert!(
            !quiet_stderr.contains("Extracting"),
            "stderr: {quiet_stderr}"
        );
        assert!(!quiet_stderr.contains("Pulled"), "stderr: {quiet_stderr}");
    }

    #[test]
    fn cli_pull_reports_missing_pubkey_file() {
        // ARRANGE
        let workspace = TempDir::new().expect("create temp dir");
        let output_dir = workspace.path().join("out");
        let missing_key = workspace.path().join("missing.pub.pem");

        // ACT
        let output = Command::new(koci_bin())
            .arg("pull")
            .arg("--image")
            .arg("127.0.0.1:9/repo:test")
            .arg("--output")
            .arg(&output_dir)
            .arg("--pub-key")
            .arg(&missing_key)
            .arg("--sig-annotation")
            .arg("dev.muak.sig")
            .output()
            .expect("run koci pull");

        // ASSERT
        assert!(!output.status.success(), "pull unexpectedly succeeded");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Failed to read key from"),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn cli_pull_uses_explicit_arch_argument() {
        // ARRANGE
        let workspace = TempDir::new().expect("create temp dir");
        let output_dir = workspace.path().join("out");
        let selected_layer =
            layer_archive(&[("etc/arch", b"arm64\n")]).expect("build layer archive");
        let selected_layer_digest = sha256_digest(&selected_layer);
        let selected_manifest_digest =
            "sha256:4444444444444444444444444444444444444444444444444444444444444444";
        let other_manifest_digest =
            "sha256:5555555555555555555555555555555555555555555555555555555555555555";
        let index = index_for_arches_json(&[
            (other_manifest_digest, "amd64", "linux"),
            (selected_manifest_digest, "arm64", "linux"),
        ])
        .expect("build index json");
        let selected_manifest =
            manifest_json_for_arch(&selected_layer_digest, selected_layer.len(), "arm64")
                .expect("build manifest json");
        let other_manifest = minimal_manifest_json().expect("build fallback manifest json");
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::index(index)),
            get(
                format!("/v2/repo/manifests/{selected_manifest_digest}"),
                HttpResponse::json(selected_manifest),
            ),
            get(
                format!("/v2/repo/manifests/{other_manifest_digest}"),
                HttpResponse::json(other_manifest),
            ),
            get(
                format!("/v2/repo/blobs/{selected_layer_digest}"),
                HttpResponse::octet_stream(selected_layer),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let output = Command::new(koci_bin())
            .arg("pull")
            .arg("--image")
            .arg(registry.reference("repo", "test"))
            .arg("--arch")
            .arg("arm64")
            .arg("--output")
            .arg(&output_dir)
            .output()
            .expect("run koci pull");

        // ASSERT
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(output_dir.join("etc/arch")).expect("read extracted file"),
            "arm64\n"
        );
    }

    #[test]
    fn cli_pull_applies_directory_modes_to_disk() {
        // ARRANGE
        let workspace = TempDir::new().expect("create temp dir");
        let output_dir = workspace.path().join("out");
        let registry = serve_structural_layer();

        // ACT
        let output = Command::new(koci_bin())
            .arg("pull")
            .arg("--image")
            .arg(registry.reference("repo", "test"))
            .arg("--output")
            .arg(&output_dir)
            .arg("--arch")
            .arg("amd64")
            .output()
            .expect("run koci pull");

        // ASSERT
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("Pulled 1 layers"), "stdout: {stdout}");
        assert_structural_tree(&output_dir);
    }

    #[test]
    fn stream_files_applies_multiple_layers_with_whiteouts() {
        // ARRANGE
        let first_layer = layer_archive(&[("etc/message", b"first\n")]).expect("build first layer");
        let second_layer = layer_archive(&[("etc/.wh.message", b""), ("etc/message", b"second\n")])
            .expect("build second layer");
        let first_digest = sha256_digest(&first_layer);
        let second_digest = sha256_digest(&second_layer);
        let manifest = manifest_with_layers_json(&[
            (
                &first_digest,
                first_layer.len(),
                "application/vnd.oci.image.layer.v1.tar+gzip",
            ),
            (
                &second_digest,
                second_layer.len(),
                "application/vnd.oci.image.layer.v1.tar+gzip",
            ),
        ])
        .expect("build manifest json");
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{first_digest}"),
                HttpResponse::octet_stream(first_layer),
            ),
            get(
                format!("/v2/repo/blobs/{second_digest}"),
                HttpResponse::octet_stream(second_layer),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let counter = PassCounter::new();
        let mut files = Vec::new();
        pull::files(
            &registry.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
            &counter,
            |entry| {
                let path = entry.path.to_owned();
                let mut contents = Vec::new();
                entry.reader.read_to_end(&mut contents)?;
                files.push(CollectedFile { path, contents });
                Ok(())
            },
        )
        .expect("stream files should succeed");

        // ASSERT
        assert_eq!(
            counter.scans(),
            2,
            "multi-layer pulls must scan every layer once for whiteouts"
        );
        assert_eq!(
            counter.extractions(),
            2,
            "each layer must be extracted once"
        );
        assert_eq!(files.len(), 1);
        assert_eq!(files.first().unwrap().path, "etc/message");
        assert_eq!(&files.first().unwrap().contents, b"second\n");
    }

    #[test]
    fn stream_files_downloads_layers_in_parallel() {
        // ARRANGE
        let marker = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
            .to_string();
        let first = format!("first-{marker}\n");
        let second = format!("second-{marker}\n");
        let first_layer =
            layer_archive(&[("etc/first", first.as_bytes())]).expect("build first layer");
        let second_layer =
            layer_archive(&[("etc/second", second.as_bytes())]).expect("build second layer");
        let first_digest = sha256_digest(&first_layer);
        let second_digest = sha256_digest(&second_layer);
        let manifest = manifest_with_layers_json(&[
            (
                &first_digest,
                first_layer.len(),
                "application/vnd.oci.image.layer.v1.tar+gzip",
            ),
            (
                &second_digest,
                second_layer.len(),
                "application/vnd.oci.image.layer.v1.tar+gzip",
            ),
        ])
        .expect("build manifest json");
        let delay = Duration::from_millis(500);
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{first_digest}"),
                HttpResponse::octet_stream(first_layer).with_delay(delay),
            ),
            get(
                format!("/v2/repo/blobs/{second_digest}"),
                HttpResponse::octet_stream(second_layer).with_delay(delay),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        collect_files(&registry.reference("repo", "test"), Arch::Amd64);

        // ASSERT
        assert_eq!(
            registry.max_concurrent(),
            2,
            "both layers must be served concurrently"
        );
    }

    #[test]
    fn parallel_downloads_respect_the_configured_limit() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let delay = Duration::from_millis(300);
        let names = ["a", "b", "c", "d"];
        let layers = names
            .iter()
            .map(|name| layer_archive(&[(*name, b"payload")]))
            .collect::<Result<Vec<_>, _>>()
            .expect("build layer archives");
        let digests: Vec<String> = layers.iter().map(|layer| sha256_digest(layer)).collect();
        let entries = digests
            .iter()
            .zip(layers.iter().map(Vec::len))
            .map(|(digest, size)| {
                (
                    digest.as_str(),
                    size,
                    "application/vnd.oci.image.layer.v1.tar+gzip",
                )
            })
            .collect::<Vec<_>>();
        let manifest = manifest_with_layers_json(&entries).expect("build manifest json");
        let mut routes = HashMap::from([get(
            "/v2/repo/manifests/bounded",
            HttpResponse::json(manifest),
        )]);
        for (digest, layer) in digests.iter().zip(&layers) {
            let route = ("GET".to_owned(), format!("/v2/repo/blobs/{digest}"));
            routes.insert(
                route,
                HttpResponse::octet_stream(layer.clone()).with_delay(delay),
            );
        }
        let registry = MockRegistry::start(routes).expect("start mock registry");
        pull::parallel::set_limit(2);

        // ACT
        collect_files(&registry.reference("repo", "bounded"), Arch::Amd64);

        // ASSERT
        assert_eq!(
            registry.max_concurrent(),
            2,
            "with the limit at 2, exactly two layers may download concurrently"
        );
    }

    #[test]
    fn stream_files_rejects_unsupported_layer_media_type() {
        // ARRANGE
        let layer = b"plain bytes".to_vec();
        let layer_digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(&layer_digest, layer.len(), "application/test")])
                .expect("build manifest json");
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let error = expect_stream_error(&registry.reference("repo", "test"));

        // ASSERT
        assert!(matches!(error, KociError::UnsupportedLayerMediaType(_)));
    }

    #[test]
    fn stream_files_allows_empty_layer_list() {
        // ARRANGE
        let registry = MockRegistry::start(HashMap::from([get(
            "/v2/repo/manifests/test",
            HttpResponse::json(manifest_with_layers_json(&[]).expect("build manifest json")),
        )]))
        .expect("start mock registry");

        // ACT
        let files = collect_files(&registry.reference("repo", "test"), Arch::Amd64);

        // ASSERT
        assert_eq!(files, Vec::<CollectedFile>::new());
    }

    #[test]
    fn stream_files_rejects_missing_blob() {
        // ARRANGE
        let layer_digest =
            "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let manifest = manifest_json(layer_digest, 1).expect("build manifest json");
        let registry = MockRegistry::start(HashMap::from([get(
            "/v2/repo/manifests/test",
            HttpResponse::json(manifest),
        )]))
        .expect("start mock registry");

        // ACT
        let error = expect_stream_error(&registry.reference("repo", "test"));

        // ASSERT
        assert!(matches!(
            error,
            KociError::Client(ClientError::Status { status: 404, .. })
        ));
    }

    #[test]
    fn annotations_return_all_annotations_of_the_selected_manifest() {
        // ARRANGE
        let layer = layer_archive(&[("etc/motd", b"hello\n")]).expect("build layer archive");
        let layer_digest = sha256_digest(&layer);
        let manifest = annotated_manifest_json(
            &layer_digest,
            layer.len(),
            &[
                (SIG_ANNOTATION, "AA"),
                (SIZES_ANNOTATION, r#"{"etc/motd":6}"#),
            ],
        )
        .expect("build annotated manifest json");

        let registry = MockRegistry::start(HashMap::from([get(
            "/v2/repo/manifests/test",
            HttpResponse::json(manifest),
        )]))
        .expect("start mock registry");

        // ACT
        let annotations = pull::annotations(
            &registry.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
        )
        .expect("read annotations");

        // ASSERT
        assert_eq!(
            annotations.get("dev.muak.sig").map(String::as_str),
            Some("AA")
        );
        assert_eq!(
            annotations.get("dev.muak.sizes").map(String::as_str),
            Some(r#"{"etc/motd":6}"#),
        );
    }

    #[test]
    fn annotations_select_the_requested_platform_manifest() {
        // ARRANGE
        let amd64_digest =
            "sha256:1111111111111111111111111111111111111111111111111111111111111111";
        let arm64_digest =
            "sha256:2222222222222222222222222222222222222222222222222222222222222222";
        let index = index_for_arches_json(&[
            (amd64_digest, "amd64", "linux"),
            (arm64_digest, "arm64", "linux"),
        ])
        .expect("build index json");
        let amd64_manifest = annotated_manifest_json(
            amd64_digest,
            1,
            &[(SIZES_ANNOTATION, r#"{"vmlinuz-amd64":1}"#)],
        )
        .expect("build amd64 manifest json");
        let arm64_manifest = annotated_manifest_json_for_arch(
            arm64_digest,
            2,
            &[(SIZES_ANNOTATION, r#"{"vmlinuz-arm64":2}"#)],
            "arm64",
        )
        .expect("build arm64 manifest json");

        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/test", HttpResponse::index(index)),
            get(
                format!("/v2/repo/manifests/{amd64_digest}"),
                HttpResponse::json(amd64_manifest),
            ),
            get(
                format!("/v2/repo/manifests/{arm64_digest}"),
                HttpResponse::json(arm64_manifest),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let annotations = pull::annotations(
            &registry.reference("repo", "test"),
            &Arch::Arm64,
            None,
            Strategy::Network,
        )
        .expect("read annotations");

        // ASSERT
        assert_eq!(
            annotations.get("dev.muak.sizes").map(String::as_str),
            Some(r#"{"vmlinuz-arm64":2}"#),
        );
    }

    #[test]
    fn annotations_are_empty_when_the_manifest_carries_none() {
        // ARRANGE
        let registry = MockRegistry::start(HashMap::from([get(
            "/v2/repo/manifests/test",
            HttpResponse::json(manifest_with_layers_json(&[]).expect("build manifest json")),
        )]))
        .expect("start mock registry");

        // ACT
        let annotations = pull::annotations(
            &registry.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
        )
        .expect("read annotations");

        // ASSERT
        assert!(annotations.is_empty());
    }

    #[test]
    fn stream_files_rejects_non_utf8_manifest_response() {
        // ARRANGE
        let registry = MockRegistry::start(HashMap::from([get(
            "/v2/repo/manifests/test",
            HttpResponse::json(vec![0xff, 0xfe, 0xfd]),
        )]))
        .expect("start mock registry");

        // ACT
        let error = pull::files(
            &registry.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
            &Noop,
            |_entry| Ok(()),
        )
        .expect_err("stream should fail");

        // ASSERT
        assert!(
            matches!(&error, KociError::Pull(message) if message.contains("not UTF-8")),
            "non-UTF-8 manifests must be rejected as bad content, got {error}"
        );
    }

    #[test]
    fn stream_files_rejects_invalid_manifest_json() {
        // ARRANGE
        let registry = MockRegistry::start(HashMap::from([get(
            "/v2/repo/manifests/test",
            HttpResponse::json(b"not json".to_vec()),
        )]))
        .expect("start mock registry");

        // ACT
        let error = pull::files(
            &registry.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
            &Noop,
            |_entry| Ok(()),
        )
        .expect_err("stream should fail");

        // ASSERT
        assert!(matches!(error, KociError::Oci(OciError::Parse(_))));
    }

    #[test]
    fn cli_push_quiet_prints_only_the_digest() {
        // ARRANGE
        let workspace = TempDir::new().expect("create temp dir");
        let source = workspace.path().join("catalog.toml");
        std::fs::write(&source, b"api_version = 1\n").expect("write test file");
        let registry = MockRegistry::start(HashMap::from([
            post(
                "/v2/repo/blobs/uploads/",
                HttpResponse::accepted("/v2/repo/blobs/uploads/u1"),
            ),
            put("/v2/repo/manifests/v1", HttpResponse::ok()),
        ]))
        .expect("start mock registry");

        // ACT
        let output = Command::new(koci_bin())
            .arg("push")
            .arg("--image")
            .arg(registry.reference("repo", "v1"))
            .arg("--file")
            .arg(&source)
            .arg("--quiet")
            .output()
            .expect("run quiet koci push");

        // ASSERT
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let digest = stdout.trim();
        assert!(digest.starts_with("sha256:"), "stdout: {stdout}");
        assert_eq!(digest.len(), "sha256:".len() + 64, "stdout: {stdout}");
        assert_eq!(stdout.lines().count(), 1, "stdout: {stdout}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("Packed"), "stderr: {stderr}");
    }

    #[test]
    fn cli_sign_signs_manifest_in_registry() {
        // ARRANGE
        let keys = generate_test_keys().expect("generate test keys");
        let workspace = TempDir::new().expect("create temp dir");
        let key_path = workspace.path().join("koci.key.pem");
        std::fs::write(&key_path, &keys.private_key_pem).expect("write private key");

        let path = "/v2/repo/manifests/test";
        let registry = MockRegistry::start(HashMap::from([
            get(
                path,
                HttpResponse::json(minimal_manifest_json().expect("build manifest json")),
            ),
            put(path, HttpResponse::ok()),
        ]))
        .expect("start mock registry");

        // ACT
        let output = Command::new(koci_bin())
            .arg("sign")
            .arg("--image")
            .arg(registry.reference("repo", "test"))
            .arg("--key")
            .arg(&key_path)
            .arg("--annotation")
            .arg("dev.muak.sig")
            .output()
            .expect("run koci sign");

        // ASSERT
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("Signed"),
            "stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );

        let request = registry
            .request("PUT", path)
            .expect("read request log")
            .unwrap_or_else(|| panic!("missing signed manifest PUT request"));
        let manifest: Value =
            serde_json::from_slice(&request.body).expect("parse signed manifest body");
        assert!(
            manifest
                .get("annotations")
                .and_then(|annotations| annotations.get("dev.muak.sig"))
                .and_then(Value::as_str)
                .is_some()
        );
    }

    #[test]
    fn cli_reports_key_file_read_error() {
        // ARRANGE
        let workspace = TempDir::new().expect("create temp dir");
        let missing_path = workspace.path().join("missing.pem");

        // ACT
        let output = Command::new(koci_bin())
            .arg("sign")
            .arg("--image")
            .arg("127.0.0.1:9/repo:test")
            .arg("--key")
            .arg(&missing_path)
            .arg("--annotation")
            .arg("dev.muak.sig")
            .output()
            .expect("run koci sign");

        // ASSERT
        assert!(!output.status.success(), "sign unexpectedly succeeded");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Failed to read key from"),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn stream_files_resumes_an_interrupted_blob_download() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let layer = plain_tar_layer("hello.txt", b"tar payload bytes").expect("build tar layer");
        let digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(digest.as_str(), layer.len(), PLAIN_LAYER_MEDIA_TYPE)])
                .expect("build manifest json");
        let split = layer.len() >> 1_usize;
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let server = ResumeServer::start(layer, manifest);
        // ACT
        let failure = pull::files(
            &server.reference("repo", "test"),
            &Arch::Amd64,
            None,
            Strategy::Network,
            &Noop,
            |_entry| Ok(()),
        )
        .expect_err("truncated blob transfer must fail");
        let collected = collect_files(&server.reference("repo", "test"), Arch::Amd64);

        // ASSERT
        assert!(matches!(
            failure,
            KociError::Client(ClientError::Network(_))
        ));
        assert_eq!(
            server.resumed_offset(),
            Some(split),
            "the resume must ask for the staged offset"
        );
        assert!(
            server.resumed_bytes() < server.layer_len(),
            "the resumed transfer must re-send fewer bytes than the whole blob"
        );
        let restored = collected
            .iter()
            .find(|file| file.path == "hello.txt")
            .expect("resumed stream yields the layer file");
        assert_eq!(restored.contents, b"tar payload bytes");
    }

    #[test]
    fn warm_cache_pull_skips_manifest_and_layer_round_trips() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let layer = plain_tar_layer("hello.txt", b"warm cache payload").expect("build tar layer");
        let digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(digest.as_str(), layer.len(), PLAIN_LAYER_MEDIA_TYPE)])
                .expect("build manifest json");
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/warm", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let first = collect_files(&registry.reference("repo", "warm"), Arch::Amd64);
        let second = collect_files(&registry.reference("repo", "warm"), Arch::Amd64);

        // ASSERT
        assert_eq!(first, second, "the warm pull must stream identical files");
        assert_eq!(
            registry
                .count("GET", "/v2/repo/manifests/warm")
                .expect("count"),
            1,
            "the warm pull must not refetch the manifest"
        );
        assert_eq!(
            registry
                .count("GET", &format!("/v2/repo/blobs/{digest}"))
                .expect("count"),
            1,
            "the warm pull must not redownload the layer"
        );
    }

    #[test]
    fn network_pull_refetches_a_republished_tag() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let old_layer = plain_tar_layer("hello.txt", b"old tag payload").expect("build old layer");
        let old_digest = sha256_digest(&old_layer);
        let old_manifest = manifest_with_layers_json(&[(
            old_digest.as_str(),
            old_layer.len(),
            PLAIN_LAYER_MEDIA_TYPE,
        )])
        .expect("build old manifest");
        let new_layer =
            plain_tar_layer("hello.txt", b"republished tag payload").expect("build new layer");
        let new_digest = sha256_digest(&new_layer);
        let new_manifest = manifest_with_layers_json(&[(
            new_digest.as_str(),
            new_layer.len(),
            PLAIN_LAYER_MEDIA_TYPE,
        )])
        .expect("build new manifest");
        let new_manifest_digest = sha256_digest(&new_manifest);
        let tag_path = "/v2/repo/manifests/republished";
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let registry = MockRegistry::start(HashMap::from([
            get(tag_path, HttpResponse::json(old_manifest)),
            get(
                format!("/v2/repo/blobs/{old_digest}"),
                HttpResponse::octet_stream(old_layer),
            ),
            get(
                format!("/v2/repo/blobs/{new_digest}"),
                HttpResponse::octet_stream(new_layer),
            ),
        ]))
        .expect("start mock registry");
        let reference = registry.reference("repo", "republished");

        // ACT
        let first = collect_files(&reference, Arch::Amd64);
        registry.set_response("GET", tag_path, HttpResponse::json(new_manifest));
        registry.set_response(
            "HEAD",
            tag_path,
            HttpResponse::ok().with_header("Docker-Content-Digest", new_manifest_digest),
        );
        let second = collect_files(&reference, Arch::Amd64);

        // ASSERT
        assert_eq!(&first.first().unwrap().contents, b"old tag payload");
        assert_eq!(
            &second.first().unwrap().contents,
            b"republished tag payload"
        );
        assert_eq!(
            registry.count("HEAD", tag_path).expect("count"),
            1,
            "the warmed tag pull must revalidate the tag once"
        );
        assert_eq!(
            registry.count("GET", tag_path).expect("count"),
            2,
            "the re-published tag must be fetched again"
        );
    }

    #[test]
    fn network_pull_serves_an_unchanged_tag_from_the_cache() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let layer = plain_tar_layer("hello.txt", b"unchanged tag payload").expect("build layer");
        let digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(digest.as_str(), layer.len(), PLAIN_LAYER_MEDIA_TYPE)])
                .expect("build manifest");
        let manifest_digest = sha256_digest(&manifest);
        let tag_path = "/v2/repo/manifests/unchanged";
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let registry = MockRegistry::start(HashMap::from([
            get(tag_path, HttpResponse::json(manifest)),
            head(
                tag_path,
                HttpResponse::ok().with_header("Docker-Content-Digest", manifest_digest),
            ),
            get(
                format!("/v2/repo/blobs/{digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");
        let reference = registry.reference("repo", "unchanged");

        // ACT
        let first = collect_files(&reference, Arch::Amd64);
        let second = collect_files(&reference, Arch::Amd64);

        // ASSERT
        assert_eq!(first, second, "the unchanged tag must serve the same files");
        assert_eq!(
            registry.count("GET", tag_path).expect("count"),
            1,
            "an unchanged tag must not be fetched again"
        );
        assert_eq!(
            registry.count("HEAD", tag_path).expect("count"),
            1,
            "only the warmed tag pull must revalidate the tag"
        );
    }

    #[test]
    fn network_pull_falls_back_when_head_has_no_digest() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let layer = plain_tar_layer("hello.txt", b"no digest payload").expect("build layer");
        let digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(digest.as_str(), layer.len(), PLAIN_LAYER_MEDIA_TYPE)])
                .expect("build manifest");
        let tag_path = "/v2/repo/manifests/nodigest";
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let registry = MockRegistry::start(HashMap::from([
            get(tag_path, HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");
        let reference = registry.reference("repo", "nodigest");

        // ACT
        let first = collect_files(&reference, Arch::Amd64);
        registry.set_response("HEAD", tag_path, HttpResponse::ok());
        let second = collect_files(&reference, Arch::Amd64);

        // ASSERT
        assert_eq!(first, second, "the fallback pull must serve the same files");
        assert_eq!(
            registry.count("GET", tag_path).expect("count"),
            2,
            "a HEAD without a digest must fall back to a manifest GET"
        );
        assert_eq!(
            registry.count("HEAD", tag_path).expect("count"),
            1,
            "only the warmed tag pull must probe the registry"
        );
    }

    #[test]
    fn network_pull_fails_when_head_returns_server_error() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let layer = plain_tar_layer("hello.txt", b"failed head payload").expect("build layer");
        let digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(digest.as_str(), layer.len(), PLAIN_LAYER_MEDIA_TYPE)])
                .expect("build manifest");
        let tag_path = "/v2/repo/manifests/headfail";
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let registry = MockRegistry::start(HashMap::from([
            get(tag_path, HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");
        let reference = registry.reference("repo", "headfail");
        collect_files(&reference, Arch::Amd64);
        let gets_before = registry.count("GET", tag_path).expect("count");
        registry.set_response("HEAD", tag_path, HttpResponse::server_error());

        // ACT
        let error = expect_stream_error(&reference);

        // ASSERT
        assert!(matches!(
            error,
            KociError::Client(ClientError::Status { status: 500, .. })
        ));
        assert_eq!(
            registry.count("GET", tag_path).expect("count"),
            gets_before,
            "a failed HEAD must not fall back to a GET"
        );
    }

    #[test]
    fn offline_pull_serves_a_warm_cache_without_the_registry() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let layer =
            plain_tar_layer("hello.txt", b"offline cache payload").expect("build tar layer");
        let digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(digest.as_str(), layer.len(), PLAIN_LAYER_MEDIA_TYPE)])
                .expect("build manifest json");
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let mut registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/offline", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");
        let reference = registry.reference("repo", "offline");

        // ACT
        let warm = collect_files(&reference, Arch::Amd64);
        let manifest_requests = registry
            .count("GET", "/v2/repo/manifests/offline")
            .expect("count");
        let layer_requests = registry
            .count("GET", &format!("/v2/repo/blobs/{digest}"))
            .expect("count");
        let probe_requests = registry.count("GET", "/v2/").expect("count");
        registry.stop();
        let offline = session::open(&reference, &Arch::Amd64, None, Strategy::CacheOnly)
            .map(|session| collect_session_files(&session))
            .expect("a cache-only session must open from the warm cache");
        let manifest_after = registry
            .count("GET", "/v2/repo/manifests/offline")
            .expect("count");
        let layer_after = registry
            .count("GET", &format!("/v2/repo/blobs/{digest}"))
            .expect("count");
        let probe_after = registry.count("GET", "/v2/").expect("count");

        // ASSERT
        assert_eq!(warm, offline, "the offline pull must stream the same files");
        assert_eq!(
            manifest_after, manifest_requests,
            "the warm offline pull must not refetch the manifest"
        );
        assert_eq!(
            layer_after, layer_requests,
            "the warm offline pull must not redownload the layer"
        );
        assert_eq!(
            probe_after, probe_requests,
            "the warm offline pull must not probe registry auth"
        );
    }

    #[test]
    fn cache_only_rejects_a_cold_cache_without_connecting() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let reference = "127.0.0.1:1/repo:cold";

        // ACT
        let result = session::open(reference, &Arch::Amd64, None, Strategy::CacheOnly);

        // ASSERT
        let Err(error) = result else {
            panic!("a cold cache must fail offline");
        };
        assert!(matches!(error, KociError::Offline { .. }), "{error:?}");
    }

    #[test]
    fn refresh_refetches_the_tag_manifest_but_not_cached_layers() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let shared = plain_tar_layer("keep.txt", b"shared layer").expect("build shared layer");
        let shared_digest = sha256_digest(&shared);
        let added = plain_tar_layer("new.txt", b"refreshed layer").expect("build added layer");
        let added_digest = sha256_digest(&added);
        let first_manifest = manifest_with_layers_json(&[(
            shared_digest.as_str(),
            shared.len(),
            PLAIN_LAYER_MEDIA_TYPE,
        )])
        .expect("build first manifest");
        let refreshed_manifest = manifest_with_layers_json(&[
            (shared_digest.as_str(), shared.len(), PLAIN_LAYER_MEDIA_TYPE),
            (added_digest.as_str(), added.len(), PLAIN_LAYER_MEDIA_TYPE),
        ])
        .expect("build refreshed manifest");
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let registry = MockRegistry::start(HashMap::from([
            get(
                "/v2/repo/manifests/refresh",
                HttpResponse::json(first_manifest),
            ),
            get(
                format!("/v2/repo/blobs/{shared_digest}"),
                HttpResponse::octet_stream(shared),
            ),
            get(
                format!("/v2/repo/blobs/{added_digest}"),
                HttpResponse::octet_stream(added),
            ),
        ]))
        .expect("start mock registry");
        let reference = registry.reference("repo", "refresh");
        let first = collect_files(&reference, Arch::Amd64);
        registry.set_response(
            "GET",
            "/v2/repo/manifests/refresh",
            HttpResponse::json(refreshed_manifest),
        );

        // ACT
        let refreshed = session::open(&reference, &Arch::Amd64, None, Strategy::Refresh)
            .map(|session| collect_session_files(&session))
            .expect("a refresh session must open");

        // ASSERT
        assert_eq!(first.len(), 1, "the warm pull serves only the shared layer");
        assert_eq!(refreshed.len(), 2, "the refresh must serve the new layer");
        assert!(
            refreshed.iter().any(|file| file.path == "new.txt"),
            "the refreshed manifest content must be returned"
        );
        assert_eq!(
            registry
                .count("GET", "/v2/repo/manifests/refresh")
                .expect("count"),
            2,
            "a refresh must re-fetch the tag manifest exactly once"
        );
        assert_eq!(
            registry
                .count("GET", &format!("/v2/repo/blobs/{shared_digest}"))
                .expect("count"),
            1,
            "the shared layer must stay cache-first on refresh"
        );
    }

    #[test]
    fn failed_refresh_keeps_the_cached_tag_reference() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let layer = plain_tar_layer("hello.txt", b"cached before refresh").expect("build layer");
        let digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(digest.as_str(), layer.len(), PLAIN_LAYER_MEDIA_TYPE)])
                .expect("build manifest json");
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/stale", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");
        let reference = registry.reference("repo", "stale");
        let warm = collect_files(&reference, Arch::Amd64);
        registry.set_response(
            "GET",
            "/v2/repo/manifests/stale",
            HttpResponse::server_error(),
        );

        // ACT
        let refresh = session::open(&reference, &Arch::Amd64, None, Strategy::Refresh);
        let cached = session::open(&reference, &Arch::Amd64, None, Strategy::CacheOnly)
            .map(|session| collect_session_files(&session))
            .expect("the cached tag reference must survive a failed refresh");

        // ASSERT
        assert!(
            refresh.is_err(),
            "a failing refresh must surface the registry error"
        );
        assert_eq!(warm, cached, "the cached tag reference must still serve");
    }

    #[test]
    fn session_demux_serves_many_consumers_in_one_pass() {
        // ARRANGE
        let layer = layer_archive(&[
            ("a", b"alpha\n"),
            ("b", b"beta\n"),
            ("c", b"gamma\n"),
            ("x/ignored", b"drain\n"),
        ])
        .expect("build layer archive");
        let digest = sha256_digest(&layer);
        let manifest = manifest_json(&digest, layer.len()).expect("build manifest json");
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/demux", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{digest}"),
                HttpResponse::octet_stream(layer),
            ),
        ]))
        .expect("start mock registry");
        let session = session::open(
            &registry.reference("repo", "demux"),
            &Arch::Amd64,
            None,
            Strategy::Network,
        )
        .expect("open session");
        let counter = PassCounter::new();
        let mut demux = Demux::by_name(HashMap::from([
            ("a".to_owned(), Vec::new()),
            ("b".to_owned(), Vec::new()),
            ("c".to_owned(), Vec::new()),
        ]))
        .with_sizes([
            ("a".to_owned(), 6_u64),
            ("b".to_owned(), 5_u64),
            ("c".to_owned(), 6_u64),
        ]);

        // ACT
        session
            .walk(&counter, |entry| demux.route(entry))
            .expect("walk session");
        let writers = demux.into_writers();

        // ASSERT
        assert_eq!(
            registry
                .count("GET", "/v2/repo/manifests/demux")
                .expect("count"),
            1,
            "the session must resolve the manifest exactly once"
        );
        assert_eq!(
            registry
                .count("GET", &format!("/v2/repo/blobs/{digest}"))
                .expect("count"),
            1,
            "each layer must be downloaded once regardless of consumers"
        );
        assert_eq!(
            counter.extractions(),
            1,
            "each layer must be decompressed once regardless of consumers"
        );
        assert_eq!(counter.scans(), 0, "single-layer sessions must not scan");
        assert_eq!(writers.get("a").expect("writer a"), b"alpha\n");
        assert_eq!(writers.get("b").expect("writer b"), b"beta\n");
        assert_eq!(writers.get("c").expect("writer c"), b"gamma\n");
    }

    #[test]
    fn lazy_layers_download_on_first_read_and_stream_from_the_store() {
        // ARRANGE
        let _serialized = CACHE_LOCK.lock().expect("cache test lock");
        let layer = plain_tar_layer("hello.txt", b"lazy layer payload").expect("build tar layer");
        let digest = sha256_digest(&layer);
        let manifest =
            manifest_with_layers_json(&[(digest.as_str(), layer.len(), PLAIN_LAYER_MEDIA_TYPE)])
                .expect("build manifest json");
        let cache = TempDir::new().expect("create cache dir");
        cache::Store::set_dir(cache.path().to_path_buf());
        let registry = MockRegistry::start(HashMap::from([
            get("/v2/repo/manifests/lazy", HttpResponse::json(manifest)),
            get(
                format!("/v2/repo/blobs/{digest}"),
                HttpResponse::octet_stream(layer.clone()),
            ),
        ]))
        .expect("start mock registry");

        // ACT
        let session = session::open(
            &registry.reference("repo", "lazy"),
            &Arch::Amd64,
            None,
            Strategy::Network,
        )
        .expect("open session");
        let lazy = session.lazy();
        let mut first_blob = Vec::new();
        let mut first = Vec::new();
        lazy.layer(0)
            .expect("layer handle")
            .blob_into(&mut first_blob)
            .expect("first blob")
            .read_to_end(&mut first)
            .expect("read blob");
        let mut second_blob = Vec::new();
        let mut second = Vec::new();
        lazy.layer(0)
            .expect("layer handle")
            .blob_into(&mut second_blob)
            .expect("second blob")
            .read_to_end(&mut second)
            .expect("read blob again");

        // ASSERT
        assert_eq!(
            lazy.count(),
            1,
            "lazy layers enumerate the resolved descriptors"
        );
        assert_eq!(
            registry
                .count("GET", &format!("/v2/repo/blobs/{digest}"))
                .expect("count"),
            1,
            "the second read must be served from the store, not the network"
        );
        assert_eq!(first, layer, "the lazy blob must stream the layer bytes");
        assert_eq!(second, layer);
    }

    #[test]
    fn copy_streams_an_oversized_blob_in_chunked_uploads() {
        // ARRANGE
        let layer = oversized_layer();
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json(&layer_digest, layer.len()).expect("build manifest json");
        let source = MockRegistry::start(HashMap::from([
            get("/v2/src/manifests/v1", HttpResponse::json(manifest)),
            get(
                format!("/v2/src/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer.clone()),
            ),
        ]))
        .expect("start source registry");
        let destination = MockRegistry::start(HashMap::from([
            post(
                "/v2/dst/blobs/uploads/",
                HttpResponse::accepted("/v2/dst/blobs/uploads/u1"),
            ),
            patch(
                "/v2/dst/blobs/uploads/u1",
                HttpResponse::accepted("/v2/dst/blobs/uploads/u1"),
            ),
            put("/v2/dst/manifests/v1", HttpResponse::ok()),
        ]))
        .expect("start destination registry");

        // ACT
        let digest = copy::run(
            &source.reference("src", "v1"),
            &destination.reference("dst", "v1"),
            &Noop,
        )
        .expect("copy should succeed");

        // ASSERT
        let patches = destination
            .matching("PATCH", "/v2/dst/blobs/uploads/u1")
            .expect("read the patch log");
        let sizes: Vec<usize> = patches.iter().map(|request| request.body.len()).collect();
        assert_eq!(
            sizes,
            [4 * 1024 * 1024, 2 * 1024 * 1024, 4096],
            "the first chunk leaves the monolithic limit, the rest follows in CHUNK_SIZE pieces"
        );
        let ranges: Vec<&str> = patches
            .iter()
            .map(|request| {
                request
                    .headers
                    .get("content-range")
                    .map(String::as_str)
                    .expect("every PATCH must carry a Content-Range")
            })
            .collect();
        assert_eq!(
            ranges,
            ["0-4194303", "4194304-6291455", "6291456-6295551"],
            "every PATCH must advance the upload offset exactly where the last one stopped"
        );
        let uploaded: Vec<u8> = patches
            .iter()
            .flat_map(|request| request.body.iter().copied())
            .collect();
        assert_eq!(
            uploaded, layer,
            "the concatenated PATCH bodies must equal the source bytes"
        );

        let commit = required_request(
            &destination,
            "PUT",
            &format!("/v2/dst/blobs/uploads/u1?digest={layer_digest}"),
        );
        assert!(
            commit.body.is_empty(),
            "the final PUT must carry the digest and no body"
        );
        let manifest_put = required_request(&destination, "PUT", "/v2/dst/manifests/v1");
        assert_eq!(digest, sha256_digest(&manifest_put.body));
    }

    #[test]
    fn copy_uploads_a_small_blob_in_a_single_put() {
        // ARRANGE
        let layer = b"small monolithic layer".to_vec();
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json(&layer_digest, layer.len()).expect("build manifest json");
        let source = MockRegistry::start(HashMap::from([
            get("/v2/src/manifests/v1", HttpResponse::json(manifest)),
            get(
                format!("/v2/src/blobs/{layer_digest}"),
                HttpResponse::octet_stream(layer.clone()),
            ),
        ]))
        .expect("start source registry");
        // No PATCH route: a chunked upload would fail on this destination.
        let destination = MockRegistry::start(HashMap::from([
            post(
                "/v2/dst/blobs/uploads/",
                HttpResponse::accepted("/v2/dst/blobs/uploads/u1"),
            ),
            put("/v2/dst/manifests/v1", HttpResponse::ok()),
        ]))
        .expect("start destination registry");

        // ACT
        copy::run(
            &source.reference("src", "v1"),
            &destination.reference("dst", "v1"),
            &Noop,
        )
        .expect("copy should succeed");

        // ASSERT
        assert_eq!(
            destination
                .count("PATCH", "/v2/dst/blobs/uploads/u1")
                .expect("count the patches"),
            0,
            "a small blob must not need a PATCH-capable registry"
        );
        let commit = required_request(
            &destination,
            "PUT",
            &format!("/v2/dst/blobs/uploads/u1?digest={layer_digest}"),
        );
        assert_eq!(
            commit.body, layer,
            "the monolithic PUT must carry the blob bytes"
        );
    }

    #[test]
    fn copy_fails_before_committing_a_blob_whose_digest_mismatches() {
        // ARRANGE
        let layer = oversized_layer();
        let layer_digest = sha256_digest(&layer);
        let manifest = manifest_json(&layer_digest, layer.len()).expect("build manifest json");
        let mut corrupted = layer;
        if let Some(last) = corrupted.last_mut() {
            *last ^= 0xff;
        }
        let source = MockRegistry::start(HashMap::from([
            get("/v2/src/manifests/v1", HttpResponse::json(manifest)),
            get(
                format!("/v2/src/blobs/{layer_digest}"),
                HttpResponse::octet_stream(corrupted),
            ),
        ]))
        .expect("start source registry");
        let destination = MockRegistry::start(HashMap::from([
            post(
                "/v2/dst/blobs/uploads/",
                HttpResponse::accepted("/v2/dst/blobs/uploads/u1"),
            ),
            patch(
                "/v2/dst/blobs/uploads/u1",
                HttpResponse::accepted("/v2/dst/blobs/uploads/u1"),
            ),
        ]))
        .expect("start destination registry");

        // ACT
        let error = copy::run(
            &source.reference("src", "v1"),
            &destination.reference("dst", "v1"),
            &Noop,
        )
        .expect_err("a digest mismatch must fail the copy");

        // ASSERT
        assert!(
            matches!(error, KociError::Client(ClientError::Push(_))),
            "the copy must fail on the blob digest check: {error}"
        );
        assert!(
            error
                .to_string()
                .contains("does not match the source bytes"),
            "the failure must name the digest mismatch: {error}"
        );
        assert!(
            destination
                .count("PATCH", "/v2/dst/blobs/uploads/u1")
                .expect("count the patches")
                > 0,
            "the mismatch must be detected after chunked uploads started"
        );
        let commits = destination
            .puts()
            .expect("read the put log")
            .into_iter()
            .filter(|request| request.path.starts_with("/v2/dst/blobs/uploads/"))
            .count();
        assert_eq!(commits, 0, "a mismatching blob must never be committed");
        assert_eq!(
            destination
                .count("PUT", "/v2/dst/manifests/v1")
                .expect("count the manifest puts"),
            0,
            "a failed blob copy must not publish the manifest"
        );
    }
}
