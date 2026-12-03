//! OCI blob cache backed by the local filesystem.

pub mod gc;
pub(crate) mod layout;
pub(crate) mod refs;
pub(crate) mod usage;
pub(crate) mod write;

use std::path::PathBuf;
use std::sync::OnceLock;

use layout::{INDEX_DIR, SHA256_PREFIX};
use oci::digest::sha256_hex;
use oci::reference::Image;

static CACHE_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();

/// A local filesystem cache for OCI blobs and tag-to-manifest mappings.
#[derive(Clone)]
pub struct Store {
    root: Option<PathBuf>,
}

impl Store {
    /// Set the cache directory programmatically.
    pub fn set_dir(path: PathBuf) {
        drop(CACHE_DIR.set(Some(path)));
    }

    /// Create a new cache.
    pub(crate) fn new() -> Self {
        Self::at(root())
    }

    /// Create a cache over `root`, or a disabled cache when it is `None`.
    #[must_use = "dropping it discards the cache root"]
    pub(crate) const fn at(root: Option<PathBuf>) -> Self {
        Self { root }
    }

    /// Return a cached manifest.
    pub(crate) fn get_manifest(&self, image: &Image, manifest_ref: &str) -> Option<String> {
        if manifest_ref.starts_with(SHA256_PREFIX) {
            let path = self.blob_path(manifest_ref)?;
            let manifest = std::fs::read_to_string(&path).ok()?;
            usage::touch(&path);
            return Some(manifest);
        }

        self.get_ref(&image.registry, &image.name, manifest_ref)
    }

    /// Store a manifest and anchor its digest for cache retention.
    pub(crate) fn put_manifest(&self, image: &Image, manifest_ref: &str, manifest: &str) {
        if manifest_ref.starts_with(SHA256_PREFIX) {
            self.put_blob(manifest_ref, manifest.as_bytes());
            self.put_ref(&image.registry, &image.name, manifest_ref, manifest);
            self.put_index(manifest_ref, manifest);
        } else {
            self.put_ref(&image.registry, &image.name, manifest_ref, manifest);
            let digest = format!("{SHA256_PREFIX}{}", sha256_hex(manifest.as_bytes()));
            self.put_index(&digest, manifest);
        }
    }

    /// Store blob bytes atomically, so a crash never leaves a partial entry.
    pub(crate) fn put_blob(&self, digest: &str, data: &[u8]) {
        if let Some(path) = self.blob_path(digest) {
            write::atomic(&path, data);
        }
    }

    /// Return the filesystem path for a blob digest.
    pub(crate) fn blob_path(&self, digest: &str) -> Option<PathBuf> {
        layout::blob(self.root.as_deref(), digest)
    }

    fn get_ref(&self, registry: &str, name: &str, tag: &str) -> Option<String> {
        let path = self.ref_path(registry, name, tag)?;
        let manifest = std::fs::read_to_string(&path).ok()?;
        usage::touch(&path);

        Some(manifest)
    }

    fn put_ref(&self, registry: &str, name: &str, tag: &str, manifest: &str) {
        let Some(path) = self.ref_path(registry, name, tag) else {
            return;
        };
        write::atomic(&path, manifest.as_bytes());
    }

    fn put_index(&self, manifest_digest: &str, manifest: &str) {
        let Some(root) = self.root.as_ref() else {
            return;
        };
        let Some(hash) = manifest_digest.strip_prefix(SHA256_PREFIX) else {
            return;
        };
        let Ok(parsed) = oci::manifest::parse(manifest) else {
            return;
        };
        let referenced = parsed
            .config
            .iter()
            .chain(&parsed.layers)
            .chain(&parsed.manifests);
        let mut body = String::new();
        for descriptor in referenced {
            body.push_str(&descriptor.digest);
            body.push('\n');
        }

        write::atomic(&root.join(INDEX_DIR).join(hash), body.as_bytes());
    }

    fn ref_path(&self, registry: &str, name: &str, tag: &str) -> Option<PathBuf> {
        let root = self.root.as_ref()?;

        Some(layout::reference(root, registry, name, tag))
    }
}

/// The resolved cache root, or `None` when both caches are disabled.
#[must_use = "callers must handle the cache being disabled"]
pub fn root() -> Option<PathBuf> {
    std::env::var("MUAK_KOCI_CACHE")
        .ok()
        .map(PathBuf::from)
        .or_else(|| CACHE_DIR.get().cloned().flatten())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::SystemTime;

    use oci::reference::Image;
    use tempfile::TempDir;

    use super::usage::use_count;
    use super::*;

    fn new_cache(dir: &TempDir) -> Store {
        Store {
            root: Some(dir.path().to_path_buf()),
        }
    }

    #[test]
    fn blob_roundtrip() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);
        let digest = "sha256:abcd1234";
        let data = b"hello blob";

        // ACT
        cache.put_blob(digest, data);
        let got = std::fs::read(cache.blob_path(digest).expect("blob path")).expect("read blob");

        // ASSERT
        assert_eq!(got, data);
    }

    #[test]
    fn blob_not_found_returns_none() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);

        // ACT / ASSERT
        assert!(
            !cache
                .blob_path("sha256:nonexistent")
                .expect("blob path")
                .exists()
        );
    }

    #[test]
    fn blob_without_sha256_prefix_returns_none() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);
        let src = tmp.path().join("src");
        std::fs::write(&src, b"data").expect("write src");
        cache.put_blob("sha256:abc", b"data");

        // ACT / ASSERT
        assert!(cache.blob_path("sha512:abc").is_none());
    }

    #[test]
    fn ref_roundtrip() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);
        let manifest = r#"{"schemaVersion":2}"#;

        // ACT
        cache.put_ref("ghcr.io", "org/image", "v1.0", manifest);
        let got = cache
            .get_ref("ghcr.io", "org/image", "v1.0")
            .expect("should find ref");

        // ASSERT
        assert_eq!(got, manifest);
    }

    #[test]
    fn tag_refs_never_expire() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);
        let image = Image::parse("ghcr.io/org/image:v1.0");
        let manifest = r#"{"schemaVersion":2}"#;
        cache.put_manifest(&image, "v1.0", manifest);
        let path = cache
            .ref_path("ghcr.io", "org/image", "v1.0")
            .expect("ref path");
        let old = SystemTime::now()
            .checked_sub(core::time::Duration::from_hours(24 * 365))
            .expect("old timestamp");
        let file = std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open ref");
        file.set_modified(old).expect("set mtime");
        drop(file);

        // ACT
        let cached = cache.get_manifest(&image, "v1.0");

        // ASSERT
        assert_eq!(
            cached.as_deref(),
            Some(manifest),
            "immutable tag refs must not expire by time"
        );
    }

    #[test]
    fn no_cache_dir_all_methods_are_noops() {
        // ARRANGE
        let cache = Store { root: None };

        // ACT
        cache.put_blob("sha256:abc", b"data");
        cache.put_ref("r", "n", "t", "{}");
        cache.put_manifest(&Image::parse("ghcr.io/org/image:v1"), "v1", "{}");

        // ASSERT
        assert!(cache.blob_path("sha256:abc").is_none());
        assert!(cache.get_ref("r", "n", "t").is_none());
    }

    #[test]
    fn manifest_cache_routes_digest_and_tag_references() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);
        let image = Image::parse("ghcr.io/org/image:v1");

        // ACT
        cache.put_manifest(&image, "sha256:abc", r#"{"kind":"digest"}"#);
        cache.put_manifest(&image, "v1", r#"{"kind":"tag"}"#);

        // ASSERT
        assert_eq!(
            cache.get_manifest(&image, "sha256:abc").as_deref(),
            Some(r#"{"kind":"digest"}"#),
            "digest references must be cached as blobs"
        );
        assert_eq!(
            cache.get_manifest(&image, "v1").as_deref(),
            Some(r#"{"kind":"tag"}"#),
            "tag references must be cached under the ref path"
        );
    }

    #[test]
    fn tag_ref_reads_refresh_mtime_and_use_count() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);
        let image = Image::parse("ghcr.io/org/image:v1");
        cache.put_manifest(&image, "v1", "{}");
        let path = cache
            .ref_path("ghcr.io", "org/image", "v1")
            .expect("ref path");
        let old = SystemTime::now()
            .checked_sub(core::time::Duration::from_hours(2))
            .expect("old timestamp");
        let file = std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open ref");
        file.set_modified(old).expect("set mtime");
        drop(file);

        // ACT
        let cached = cache.get_manifest(&image, "v1");

        // ASSERT
        let modified = std::fs::metadata(&path)
            .expect("ref meta")
            .modified()
            .expect("ref mtime");
        assert_eq!(cached.as_deref(), Some("{}"));
        assert!(modified > old, "a tag hit must refresh the ref mtime");
        assert_eq!(use_count(&path), 1, "a tag hit must bump the ref use count");
    }

    #[test]
    fn manifest_reads_touch_digest_blobs_and_tag_refs() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);
        let image = Image::parse("ghcr.io/org/image:v1");
        cache.put_manifest(&image, "sha256:abc", "{}");
        cache.put_manifest(&image, "v1", "{}");
        let digest_path = cache.blob_path("sha256:abc").expect("blob path");
        let tag_path = cache
            .ref_path("ghcr.io", "org/image", "v1")
            .expect("ref path");

        // ACT
        cache.get_manifest(&image, "sha256:abc").expect("digest");
        cache.get_manifest(&image, "v1").expect("tag");

        // ASSERT
        assert_eq!(use_count(&digest_path), 1, "digest hits must be counted");
        assert_eq!(use_count(&tag_path), 1, "tag ref hits must be counted");
    }

    #[test]
    fn manifest_index_records_config_layers_and_manifests() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let cache = new_cache(&tmp);
        let image = Image::parse("ghcr.io/org/image:v1");
        let manifest = r#"{
            "schemaVersion": 2,
            "config": {"digest": "sha256:cfg"},
            "layers": [{"digest": "sha256:layer"}],
            "manifests": [{"digest": "sha256:platform"}]
        }"#;

        // ACT
        cache.put_manifest(&image, "sha256:multi", manifest);
        let indexed = std::fs::read_to_string(tmp.path().join("index/multi")).expect("index file");

        // ASSERT
        assert_eq!(indexed, "sha256:cfg\nsha256:layer\nsha256:platform\n");
    }

    #[test]
    fn set_cache_dir_takes_effect() {
        // ARRANGE
        let _: Option<()> = CACHE_DIR.set(Some(PathBuf::from("/some/cache"))).ok();

        // ACT
        let cache = Store::new();

        // ASSERT
        assert_eq!(cache.root, Some(PathBuf::from("/some/cache")));
    }
}
