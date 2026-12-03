//! Reachability of digests kept in the koci pull cache.

use core::hash::BuildHasher;
use std::collections::HashSet;
use std::path::Path;

use oci::digest::sha256_hex;

use super::layout::{self, BLOBS_DIR, INDEX_DIR, REFS_DIR, SHA256_PREFIX};

/// Every digest reachable from the tag references under `root`.
#[must_use = "ignoring it deletes digests other images still use"]
pub(crate) fn shared_digests(root: &Path) -> HashSet<String> {
    let mut digests = HashSet::new();
    let mut pending = Vec::new();
    ref_manifest_digests(&root.join(REFS_DIR), &mut pending);

    while let Some(digest) = pending.pop() {
        if digests.contains(&digest) {
            continue;
        }
        pending.extend(index_digests(root, &digest));
        digests.insert(digest);
    }

    digests
}

/// Whether `path` holds cache metadata that every cached image depends on.
#[must_use = "callers must keep the metadata every image depends on"]
pub(crate) fn is_metadata(root: &Path, path: &Path) -> bool {
    matches!(layout::subtree(root, path), Some(REFS_DIR | INDEX_DIR))
}

/// Whether `path` is still referenced by something kept in the cache.
#[must_use = "callers must keep entries the cache still references"]
pub(crate) fn is_shared<S: BuildHasher>(
    root: &Path,
    path: &Path,
    shared: &HashSet<String, S>,
) -> bool {
    if matches!(layout::subtree(root, path), Some(REFS_DIR)) {
        return true;
    }
    let Some(hash) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let digest = format!("{SHA256_PREFIX}{hash}");
    if !shared.contains(&digest) {
        return false;
    }

    match layout::subtree(root, path) {
        Some(INDEX_DIR) => root.join(INDEX_DIR).join(hash) == path,
        Some(BLOBS_DIR) => layout::blob(Some(root), &digest).as_deref() == Some(path),
        _ => false,
    }
}

fn ref_manifest_digests(dir: &Path, digests: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            ref_manifest_digests(&path, digests);
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        digests.push(format!("{SHA256_PREFIX}{}", sha256_hex(&bytes)));
    }
}

fn index_digests(root: &Path, digest: &str) -> Vec<String> {
    let Some(hash) = digest.strip_prefix(SHA256_PREFIX) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(root.join(INDEX_DIR).join(hash)) else {
        return Vec::new();
    };

    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use oci::digest::sha256_hex;
    use oci::reference::Image;
    use tempfile::TempDir;

    use super::super::Store;
    use super::super::layout::SHA256_PREFIX;
    use super::{is_metadata, is_shared, shared_digests};

    fn store(root: &Path) -> Store {
        Store::at(Some(root.to_path_buf()))
    }

    #[test]
    fn shared_digests_follows_tag_refs() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = store(tmp.path());
        let image = Image::parse("ghcr.io/org/image:v1");
        let manifest = r#"{"schemaVersion":2,"layers":[{"digest":"sha256:layer"}]}"#;
        let ref_digest = format!("sha256:{}", sha256_hex(manifest.as_bytes()));

        // ACT
        cache.put_manifest(&image, "v1", manifest);
        let digests = shared_digests(tmp.path());

        // ASSERT
        assert!(
            digests.contains(&ref_digest),
            "the digest of a tag ref manifest is shared"
        );
        assert!(
            digests.contains("sha256:layer"),
            "referenced digests are shared"
        );
    }

    #[test]
    fn shared_digests_skips_orphan_index_files() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = store(tmp.path());
        let manifest = r#"{"schemaVersion":2,"layers":[{"digest":"sha256:orphaned"}]}"#;

        // ACT
        cache.put_index("sha256:orphan", manifest);
        let digests = shared_digests(tmp.path());
        let path = tmp.path().join("index/orphan");

        // ASSERT
        assert!(
            !digests.contains("sha256:orphan"),
            "an index file no anchored manifest reaches must not share its digest"
        );
        assert!(
            !is_shared(tmp.path(), &path, &digests),
            "an orphan index file is unshared"
        );
    }

    #[test]
    fn deleting_the_tag_ref_unshares_everything() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = store(tmp.path());
        let image = Image::parse("ghcr.io/org/image:v1");
        let manifest = r#"{"schemaVersion":2,"layers":[{"digest":"sha256:layer"}]}"#;
        cache.put_manifest(&image, "v1", manifest);
        let ref_path = cache
            .ref_path("ghcr.io", "org/image", "v1")
            .expect("ref path");

        // ACT
        std::fs::remove_file(&ref_path).expect("remove ref");
        let digests = shared_digests(tmp.path());

        // ASSERT
        assert!(
            digests.is_empty(),
            "without a tag ref nothing is shared any more"
        );
    }

    #[test]
    fn shared_digests_follows_a_manifest_list_child() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = store(tmp.path());
        let image = Image::parse("ghcr.io/org/image:v1");
        let child = r#"{"schemaVersion":2,"layers":[{"digest":"sha256:childlayer"}]}"#;
        let child_digest = format!("sha256:{}", sha256_hex(child.as_bytes()));
        cache.put_manifest(&image, &child_digest, child);
        let list = format!(r#"{{"schemaVersion":2,"manifests":[{{"digest":"{child_digest}"}}]}}"#);

        // ACT
        cache.put_manifest(&image, "v1", &list);
        let digests = shared_digests(tmp.path());

        // ASSERT
        assert!(
            digests.contains(&child_digest),
            "the child manifest of a manifest list is shared"
        );
        assert!(
            digests.contains("sha256:childlayer"),
            "digests of the child manifest are shared"
        );
    }

    #[test]
    fn shared_digests_ignores_a_missing_index() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");

        // ACT
        let digests = shared_digests(tmp.path());

        // ASSERT
        assert!(digests.is_empty());
    }

    #[test]
    fn refs_are_shared_metadata() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("refs/registry/image/tag");
        let shared = HashSet::new();

        // ACT
        let metadata = is_metadata(tmp.path(), &path);
        let kept = is_shared(tmp.path(), &path, &shared);

        // ASSERT
        assert!(metadata, "refs are cache metadata");
        assert!(kept, "refs are shared");
    }

    #[test]
    fn index_entries_are_shared_metadata() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("index/abcd1234");
        let shared = HashSet::new();

        // ACT
        let metadata = is_metadata(tmp.path(), &path);
        let kept = is_shared(tmp.path(), &path, &shared);

        // ASSERT
        assert!(metadata, "index entries are cache metadata");
        assert!(
            !kept,
            "an index entry whose manifest digest is absent is unshared"
        );
    }

    #[test]
    fn blob_is_shared_when_its_digest_is_in_the_set() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("blobs/sha256/abcd1234");
        let shared: HashSet<String> = ["sha256:abcd1234".to_owned()].into_iter().collect();

        // ACT
        let metadata = is_metadata(tmp.path(), &path);
        let kept = is_shared(tmp.path(), &path, &shared);

        // ASSERT
        assert!(!metadata, "blobs are not cache metadata");
        assert!(kept, "a blob with a shared digest is kept");
    }

    #[test]
    fn manifest_blob_layout_matches_is_shared() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = store(tmp.path());
        let image = Image::parse("ghcr.io/org/image:v1");
        let manifest = r#"{"schemaVersion":2,"layers":[{"digest":"sha256:layer"}]}"#;
        let digest = format!("sha256:{}", sha256_hex(manifest.as_bytes()));
        cache.put_manifest(&image, &digest, manifest);

        // ACT
        let path = cache.blob_path(&digest).expect("blob path");
        let shared = shared_digests(tmp.path());

        // ASSERT
        assert!(
            is_shared(tmp.path(), &path, &shared),
            "a manifest written by the store must be shared at its blob path"
        );
    }

    #[test]
    fn digest_pinned_pull_stays_shared() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = store(tmp.path());
        let image = Image::parse("ghcr.io/org/image@sha256:abc");
        let manifest = r#"{"schemaVersion":2,"config":{"digest":"sha256:cfg"},"layers":[{"digest":"sha256:layer"}]}"#;
        let digest = format!("sha256:{}", sha256_hex(manifest.as_bytes()));

        // ACT
        cache.put_manifest(&image, &digest, manifest);
        let digests = shared_digests(tmp.path());

        // ASSERT
        let blob = cache.blob_path(&digest).expect("blob path");
        let index = tmp
            .path()
            .join("index")
            .join(digest.trim_start_matches(SHA256_PREFIX));
        assert!(
            is_shared(tmp.path(), &blob, &digests),
            "a manifest pulled by digest is shared at its blob path"
        );
        assert!(
            is_shared(tmp.path(), &index, &digests),
            "the index entry of a digest-pinned manifest is shared"
        );
        assert!(
            digests.contains("sha256:cfg") && digests.contains("sha256:layer"),
            "the config and layers of a digest-pinned manifest are shared"
        );
    }

    #[test]
    fn blob_is_unshared_without_a_matching_digest() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("blobs/sha256/abcd1234");
        let shared: HashSet<String> = ["sha256:other".to_owned()].into_iter().collect();

        // ACT
        let kept = is_shared(tmp.path(), &path, &shared);

        // ASSERT
        assert!(!kept, "a blob no manifest references is unshared");
    }

    #[test]
    fn unrelated_paths_are_not_metadata_nor_shared() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("misc/abcd1234");
        let shared: HashSet<String> = ["sha256:abcd1234".to_owned()].into_iter().collect();

        // ACT
        let metadata = is_metadata(tmp.path(), &path);
        let kept = is_shared(tmp.path(), &path, &shared);

        // ASSERT
        assert!(!metadata, "only refs and index are cache metadata");
        assert!(!kept, "paths outside the layout are unshared");
    }
}
