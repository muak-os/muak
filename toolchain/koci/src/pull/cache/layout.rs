//! On-disk layout of the koci pull cache.

use std::path::{Path, PathBuf};

/// Subtree holding in-progress ingests, shared with the content store.
pub(crate) const INGEST_DIR: &str = "ingest";

pub(crate) const REFS_DIR: &str = "refs";
pub(crate) const INDEX_DIR: &str = "index";
pub(crate) const BLOBS_DIR: &str = "blobs";
pub(crate) const SHA256_PREFIX: &str = "sha256:";
pub(crate) const SHA256_ALGORITHM: &str = "sha256";

/// The filesystem path for a committed blob digest.
pub(crate) fn blob(root: Option<&Path>, digest: &str) -> Option<PathBuf> {
    let hash = digest.strip_prefix(SHA256_PREFIX)?;

    Some(root?.join(BLOBS_DIR).join(SHA256_ALGORITHM).join(hash))
}

/// The filesystem path for a tag reference.
pub(crate) fn reference(root: &Path, registry: &str, name: &str, tag: &str) -> PathBuf {
    root.join(REFS_DIR).join(registry).join(name).join(tag)
}

pub(crate) fn subtree<'a>(root: &Path, path: &'a Path) -> Option<&'a str> {
    let relative = path.strip_prefix(root).ok()?;

    relative.components().next()?.as_os_str().to_str()
}
