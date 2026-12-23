//! Signed certificates staged for client pickup.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;
use fs_atomic_linux::{AllowOverwrite, AtomicFile};
use tokio::fs;

use super::csr;
use crate::secrets;

/// Stores a signed certificate in staging for client pickup.
pub(crate) async fn store(fingerprint: &str, cert_pem: &str) -> Result<()> {
    let dir = dir();
    let path = path(fingerprint);
    let cert = cert_pem.to_owned();

    tokio::task::spawn_blocking(move || -> Result<()> {
        std::fs::create_dir_all(&dir)?;
        AtomicFile::new(&path, AllowOverwrite).write(|file| file.write_all(cert.as_bytes()))?;

        Ok(())
    })
    .await??;

    Ok(())
}

/// Loads the staged certificate of `fingerprint` together with the CA certificate.
pub(crate) fn load(fingerprint: &str) -> Result<(String, String)> {
    let ca_pem = csr::ca_cert_pem()?;
    let cert_pem = std::fs::read_to_string(path(fingerprint))?;

    Ok((ca_pem, cert_pem))
}

/// Removes the staged certificate of `fingerprint` when present.
pub(crate) async fn remove(fingerprint: &str) -> Result<()> {
    let path = path(fingerprint);
    if path.exists() {
        fs::remove_file(&path).await?;
    }

    Ok(())
}

fn dir() -> PathBuf {
    Path::new(secrets::DIR).join("staging")
}

fn path(fingerprint: &str) -> PathBuf {
    dir().join(format!("{fingerprint}.crt"))
}
