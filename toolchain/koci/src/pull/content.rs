//! Content-addressed store for layer blobs.

use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use oci::digest::Verifier;

use super::cache;
use crate::error::{KociError, Result};

/// Age at which an orphaned ingest file is garbage collected.
const STALE_INGEST: Duration = Duration::from_mins(60);

/// Size of the staging read window while hashing a resume prefix.
const PREFIX_WINDOW: usize = 16 * 1024;

/// Sequence number for unique ingest file names.
static INGEST_SEQ: AtomicUsize = AtomicUsize::new(0);

/// Staging files claimed by an in-progress ingest, per digest.
static CLAIMED_STAGES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

/// A content-addressed store holding layer blobs under `blobs/sha256/`.
#[derive(Clone, Debug)]
pub(crate) struct Content {
    root: Option<PathBuf>,
}

impl Content {
    /// Create a content store over the cache root shared with the manifest
    /// cache, and garbage collect stale ingest files.
    #[must_use = "dropping it discards the content store"]
    pub(crate) fn new() -> Self {
        let content = Self::at(cache::root());
        content.gc();

        content
    }

    /// Create a content store over `root`, or a disabled store when it is `None`.
    #[must_use = "dropping it discards the content store"]
    pub(crate) const fn at(root: Option<PathBuf>) -> Self {
        Self { root }
    }

    /// Atomically write a committed blob into the store, disabled stores ignore it.
    pub(crate) fn store(&self, digest: &str, bytes: &[u8]) {
        let Some(path) = cache::layout::blob(self.root.as_deref(), digest) else {
            return;
        };
        cache::write::atomic(&path, bytes);
    }

    /// The root directory backing the store, or `None` when disabled.
    #[must_use = "callers must handle a disabled store"]
    pub(crate) fn disk(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// The committed size of a blob, or `None` when it is not stored.
    pub(crate) fn has_blob(&self, digest: &str) -> Option<u64> {
        let path = cache::layout::blob(self.root.as_deref(), digest)?;
        let size = std::fs::metadata(&path).ok()?.len();
        cache::usage::touch(&path);

        Some(size)
    }

    /// Open a committed blob for sequential streaming reads.
    ///
    /// # Errors
    ///
    /// Returns an IO error when the blob is not stored.
    pub(crate) fn open_blob(&self, digest: &str) -> std::io::Result<File> {
        let path = cache::layout::blob(self.root.as_deref(), digest).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "digest without sha256 prefix",
            )
        })?;

        File::open(path)
    }

    /// Start an ingest of `digest` into its staging file.
    ///
    /// # Errors
    ///
    /// Returns an error when the store is disabled or the digest has no `sha256:` prefix.
    pub(crate) fn blob_writer(&self, digest: &str) -> Result<Ingest> {
        let target = cache::layout::blob(self.root.as_deref(), digest)
            .ok_or_else(|| KociError::Pull(format!("digest without sha256 prefix: {digest}")))?;
        let root = self.root.as_ref().ok_or_else(|| {
            KociError::Pull("no content store configured for blob ingest".to_owned())
        })?;
        let staging_dir = root.join(cache::layout::INGEST_DIR);
        std::fs::create_dir_all(&staging_dir).map_err(KociError::IoError)?;
        let hash = digest.trim_prefix("sha256:");
        let canonical = staging_dir.join(format!("{hash}.part"));

        if !claim_staging(&canonical) {
            return Self::detached_ingest(&staging_dir, target, digest);
        }
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&canonical)
            .map_err(KociError::IoError)?;
        let resume_offset = file.metadata().map_err(KociError::IoError)?.len();

        Ok(Ingest {
            staging_path: canonical,
            target_path: target,
            file,
            committed: false,
            resumable: true,
            resume_offset,
        })
    }

    fn detached_ingest(staging_dir: &Path, target: PathBuf, digest: &str) -> Result<Ingest> {
        let seq = INGEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let hash = digest.trim_prefix("sha256:");
        let staging = staging_dir.join(format!("{hash}.{seq}.part"));
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&staging)
            .map_err(KociError::IoError)?;

        Ok(Ingest {
            staging_path: staging,
            target_path: target,
            file,
            committed: false,
            resumable: false,
            resume_offset: 0,
        })
    }

    fn gc(&self) {
        let Some(ref root) = self.root else { return };
        let Ok(entries) = std::fs::read_dir(root.join(cache::layout::INGEST_DIR)) else {
            return;
        };
        for stale in entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| stale_staging(path))
        {
            drop(std::fs::remove_file(stale));
        }
    }
}

/// A streaming write end for a blob being fetched, with atomic commitment.
pub(crate) struct Ingest {
    staging_path: PathBuf,
    target_path: PathBuf,
    file: File,
    committed: bool,
    resumable: bool,
    resume_offset: u64,
}

impl Ingest {
    /// The staged byte count a following fetch can resume from.
    #[must_use = "callers need the offset to resume the download"]
    pub(crate) const fn resume_offset(&self) -> u64 {
        self.resume_offset
    }

    /// Discard the staged bytes and start over from an empty staging file.
    ///
    /// # Errors
    ///
    /// Returns an error when the staging file cannot be truncated.
    pub(crate) fn restart(&mut self) -> Result<()> {
        self.file.set_len(0).map_err(KociError::IoError)?;
        self.resume_offset = 0;

        Ok(())
    }

    /// Feed the already-staged bytes into `verifier`, so a resumed fetch hashes
    /// the complete blob.
    ///
    /// # Errors
    ///
    /// Returns an error when the staging file cannot be read back in full.
    pub(crate) fn hash_prefix(&self, verifier: &mut Verifier) -> Result<()> {
        let staging = File::open(&self.staging_path).map_err(KociError::IoError)?;
        let mut limited = staging.take(self.resume_offset);
        let hashed = pump_prefix(&mut limited, verifier)?;
        if hashed != self.resume_offset {
            return Err(KociError::Pull(
                "staging file shorter than its resume offset".to_owned(),
            ));
        }

        Ok(())
    }

    /// Verify the streamed bytes and atomically commit them into the store.
    ///
    /// # Errors
    ///
    /// Returns an error when the bytes do not match `digest`, the file metadata cannot be read,
    /// or the rename fails. A digest mismatch discards the staging file; an
    /// interrupted fetch keeps it for a later resume.
    pub(crate) fn commit(mut self, verifier: Verifier) -> Result<u64> {
        self.file.flush().map_err(KociError::IoError)?;
        let size = self.file.metadata().map_err(KociError::IoError)?.len();
        verifier.verify().map_err(|error| {
            self.resumable = false;
            KociError::Oci(error)
        })?;
        if let Some(parent) = self.target_path.parent() {
            std::fs::create_dir_all(parent).map_err(KociError::IoError)?;
        }
        std::fs::rename(&self.staging_path, &self.target_path).map_err(KociError::IoError)?;
        self.committed = true;

        Ok(size)
    }
}

impl std::io::Write for Ingest {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.file.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

impl Drop for Ingest {
    fn drop(&mut self) {
        if !self.committed && !self.resumable {
            drop(std::fs::remove_file(&self.staging_path));
        }
        release_staging(&self.staging_path);
    }
}

fn claim_staging(path: &Path) -> bool {
    let claimed = CLAIMED_STAGES.get_or_init(|| Mutex::new(HashSet::new()));
    let mut claimed = claimed.lock().unwrap_or_else(PoisonError::into_inner);

    claimed.insert(path.to_string_lossy().into_owned())
}

fn release_staging(path: &Path) {
    let Some(claimed) = CLAIMED_STAGES.get() else {
        return;
    };
    claimed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&path.to_string_lossy().into_owned());
}

fn pump_prefix(read: &mut impl Read, verifier: &mut Verifier) -> Result<u64> {
    let mut buffer = [0_u8; PREFIX_WINDOW];
    let mut hashed = 0_u64;
    loop {
        let chunk_len = read.read(&mut buffer).map_err(KociError::IoError)?;
        if chunk_len == 0 {
            return Ok(hashed);
        }
        if let Some(chunk) = buffer.get(..chunk_len) {
            verifier.update(chunk);
        }
        hashed = hashed.saturating_add(u64::try_from(chunk_len).unwrap_or(u64::MAX));
    }
}

fn stale_staging(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = metadata.modified() else {
        return false;
    };

    SystemTime::now()
        .duration_since(modified)
        .unwrap_or_default()
        > STALE_INGEST
}

#[cfg(test)]
mod tests {
    use oci::digest::sha256_hex;
    use tempfile::TempDir;

    use super::*;

    fn content_at(tmp: &TempDir) -> Content {
        Content {
            root: Some(tmp.path().to_path_buf()),
        }
    }

    fn digest_of(data: &[u8]) -> String {
        format!("sha256:{}", sha256_hex(data))
    }

    fn committed_store_with(tmp: &TempDir) -> (Content, String, Vec<u8>) {
        let data: Vec<u8> = vec![0xA5_u8; 10_000];
        let content = content_at(tmp);
        let digest = digest_of(&data);
        ingest_then_commit(&content, &digest, &data);

        (content, digest, data)
    }

    fn ingest_then_commit(content: &Content, digest: &str, data: &[u8]) {
        let mut ingest = content.blob_writer(digest).expect("start ingest");
        let verifier = ingest_and_verify(&mut ingest, digest, data);
        ingest.commit(verifier).expect("commit blob");
    }

    fn ingest_and_verify(ingest: &mut Ingest, digest: &str, data: &[u8]) -> Verifier {
        let mut verifier = Verifier::new(digest).expect("verifier");
        for chunk in data.chunks(4096) {
            verifier.update(chunk);
            ingest.write_all(chunk).expect("write bytes");
        }

        verifier
    }

    #[test]
    fn commit_moves_the_ingest_into_the_blobs_tree() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let data = b"hello blob";
        let content = content_at(&tmp);
        let digest = digest_of(data);

        // ACT
        ingest_then_commit(&content, &digest, data);
        let none_left = std::fs::read_dir(tmp.path().join("ingest"))
            .expect("read ingest dir")
            .next()
            .is_none();

        // ASSERT
        assert_eq!(
            content.has_blob(&digest),
            Some(u64::try_from(data.len()).expect("size"))
        );
        assert!(none_left, "the ingest file must be gone");
    }

    #[test]
    fn committed_blobs_stream_back_unchanged() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let (content, digest, data) = committed_store_with(&tmp);

        // ACT
        let mut bytes = Vec::new();
        content
            .open_blob(&digest)
            .expect("open blob")
            .read_to_end(&mut bytes)
            .expect("read blob");

        // ASSERT
        assert_eq!(bytes, data);
    }

    #[test]
    fn store_roundtrips_a_committed_blob() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let content = Content::at(Some(tmp.path().to_path_buf()));
        let data = b"stored directly without an ingest";
        let digest = digest_of(data);

        // ACT
        content.store(&digest, data);
        let mut bytes = Vec::new();
        content
            .open_blob(&digest)
            .expect("open stored blob")
            .read_to_end(&mut bytes)
            .expect("read stored blob");

        // ASSERT
        assert_eq!(
            content.has_blob(&digest),
            Some(u64::try_from(data.len()).expect("size"))
        );
        assert_eq!(bytes, data);
    }

    #[test]
    fn detached_ingests_leave_no_files_behind() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let content = content_at(&tmp);
        let digest = digest_of(b"detached ingests never leave staging files");
        let _holder = content.blob_writer(&digest).expect("hold the claim");

        // ACT
        drop(content.blob_writer(&digest).expect("detached ingest"));

        // ASSERT
        assert!(content.has_blob(&digest).is_none());
        let staged = std::fs::read_dir(tmp.path().join("ingest"))
            .expect("read ingest dir")
            .count();
        assert_eq!(staged, 1, "detached staging must be cleaned up");
    }

    #[test]
    fn aborted_ingests_keep_their_staged_bytes_for_resume() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let content = content_at(&tmp);
        let digest = digest_of(b"a staged prefix that a later fetch resumes");

        // ACT
        {
            let mut ingest = content.blob_writer(&digest).expect("start ingest");
            ingest.write_all(b"stage").expect("write bytes");
        }
        let resumed = content.blob_writer(&digest).expect("reclaim ingest");

        // ASSERT
        assert_eq!(
            resumed.resume_offset(),
            u64::try_from(b"stage".len()).unwrap_or_default(),
            "the resume offset must match the staged bytes"
        );
    }

    #[test]
    fn contended_ingests_never_resume_and_still_commit() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let content = content_at(&tmp);
        let data = b"complete blob bytes streamed by the winning ingest";
        let digest = digest_of(data);

        // ACT
        let _holder = content.blob_writer(&digest).expect("hold the claim");
        let mut loser = content.blob_writer(&digest).expect("contended ingest");
        assert_eq!(loser.resume_offset(), 0, "contended ingests never resume");
        let verifier = ingest_and_verify(&mut loser, &digest, data);
        loser.commit(verifier).expect("commit blob");

        // ASSERT
        let mut bytes = Vec::new();
        content
            .open_blob(&digest)
            .expect("open blob")
            .read_to_end(&mut bytes)
            .expect("read blob");
        assert_eq!(bytes, data);
    }

    #[test]
    fn digest_mismatch_rejects_the_ingest_and_cleans_up() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let content = content_at(&tmp);
        let digest = digest_of(b"committed content");
        let other = digest_of(b"someone corrupting the stream");

        // ACT
        let mut ingest = content.blob_writer(&digest).expect("start ingest");
        ingest_and_verify(&mut ingest, &other, b"corrupted bytes");
        let error = ingest
            .commit(Verifier::new(&digest).expect("verifier"))
            .expect_err("commit must fail");

        // ASSERT
        assert!(
            error.to_string().contains("sha256:"),
            "commit must report the digest mismatch: {error}"
        );
        assert!(content.has_blob(&digest).is_none());
        assert!(content.has_blob(&other).is_none());
    }

    #[test]
    fn fresh_ingest_files_survive_garbage_collection() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let content = content_at(&tmp);
        let ingest = tmp.path().join("ingest/fresh.part");
        let stale = tmp.path().join("ingest/stale.part");
        std::fs::create_dir_all(tmp.path().join("ingest")).expect("create ingest dir");
        std::fs::write(&ingest, b"still being written").expect("write fresh");
        std::fs::write(&stale, b"abandoned").expect("write stale");
        let old = SystemTime::now()
            .checked_sub(STALE_INGEST + Duration::from_mins(1))
            .expect("old timestamp");
        let stale_file = File::options()
            .write(true)
            .open(&stale)
            .expect("open stale");
        stale_file.set_modified(old).expect("set mtime");
        drop(stale_file);

        // ACT
        content.gc();

        // ASSERT
        assert!(ingest.exists(), "fresh ingests must survive");
        assert!(!stale.exists(), "stale ingests must be collected");
    }

    #[test]
    fn has_blob_refreshes_the_blob_mtime() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let (content, digest, _data) = committed_store_with(&tmp);
        let path = content
            .disk()
            .expect("store root")
            .join("blobs/sha256")
            .join(digest.strip_prefix("sha256:").expect("digest prefix"));
        let old = SystemTime::now()
            .checked_sub(Duration::from_hours(2))
            .expect("old timestamp");
        let file = File::options().write(true).open(&path).expect("open blob");
        file.set_modified(old).expect("set mtime");
        drop(file);

        // ACT
        content.has_blob(&digest).expect("blob present");

        // ASSERT
        let modified = std::fs::metadata(&path)
            .expect("blob meta")
            .modified()
            .expect("blob mtime");
        assert!(
            modified > old,
            "has_blob must refresh the blob mtime for pruning"
        );
    }

    #[test]
    fn disabled_content_stays_in_memory_mode() {
        // ARRANGE
        let content = Content { root: None };

        // ACT / ASSERT
        assert!(content.disk().is_none());
        assert!(content.has_blob("sha256:abc").is_none());
        assert!(
            content.blob_writer("sha256:abc").is_err(),
            "ingest must refuse when no store is configured"
        );
    }
}
