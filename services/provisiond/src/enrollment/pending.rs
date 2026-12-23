//! Certificate signing requests waiting for approval.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::Result;
use fs_atomic_linux::{AtomicError, AtomicFile, DisallowOverwrite};
use tokio::fs;

use crate::secrets;

/// A certificate signing request waiting for approval.
pub(crate) struct Csr {
    /// Fingerprint of the public key that signed the request.
    pub fingerprint: String,
    /// Submission time in seconds since the Unix epoch.
    pub submitted_at: String,
}

/// Returns whether a pending CSR for `fingerprint` exists on disk.
pub(crate) fn exists(fingerprint: &str) -> bool {
    path(fingerprint).exists()
}

/// Reads the pending CSR of `fingerprint`.
pub(crate) async fn read(fingerprint: &str) -> Result<String> {
    Ok(fs::read_to_string(path(fingerprint)).await?)
}

/// Removes the pending CSR of `fingerprint`, ignoring removal errors.
pub(crate) async fn remove(fingerprint: &str) {
    let _removed = fs::remove_file(path(fingerprint)).await;
}

/// Stores a pending CSR on disk, failing when a CSR for the same key exists.
pub(crate) async fn store(fingerprint: &str, csr_pem: &str) -> Result<()> {
    let dir = dir();
    let path = path(fingerprint);
    let csr = csr_pem.to_owned();

    tokio::task::spawn_blocking(move || -> Result<()> {
        std::fs::create_dir_all(&dir)?;
        AtomicFile::new(&path, DisallowOverwrite).write(|file| file.write_all(csr.as_bytes()))?;

        Ok(())
    })
    .await??;

    Ok(())
}

/// Lists the pending CSRs currently on disk.
pub(crate) async fn list() -> Result<Vec<Csr>> {
    let dir = dir();
    if !fs::try_exists(&dir).await? {
        return Ok(Vec::new());
    }

    let mut csrs = Vec::new();
    let mut entries = fs::read_dir(dir).await?;

    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();

        if path.extension().is_some_and(|ext| ext == "pem")
            && let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
        {
            let metadata = fs::metadata(&path).await?;
            let submitted_at = metadata
                .created()
                .or_else(|_| metadata.modified())
                .map_or_default(epoch_seconds);

            csrs.push(Csr {
                fingerprint: stem.to_owned(),
                submitted_at,
            });
        }
    }

    Ok(csrs)
}

/// Returns whether `error` reports a pending CSR that is already stored.
pub(crate) fn is_duplicate(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<AtomicError<std::io::Error>>()
        .is_some_and(|error| {
            matches!(
                error,
                AtomicError::Io { source, .. }
                    if source.kind() == std::io::ErrorKind::AlreadyExists
            )
        })
}

fn dir() -> PathBuf {
    Path::new(secrets::DIR).join("pending")
}

fn path(fingerprint: &str) -> PathBuf {
    dir().join(format!("{fingerprint}.pem"))
}

fn epoch_seconds(timestamp: SystemTime) -> String {
    timestamp
        .duration_since(std::time::UNIX_EPOCH)
        .map_or_default(|duration| duration.as_secs().to_string())
}
