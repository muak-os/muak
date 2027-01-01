//! STATE partition initialization: writes config, auth, PKI, and Secure Boot keys to disk.

use std::io::Write as _;
use std::path::Path;

use anyhow::{Context as _, Result};
use config::auth;
use config::system::CONFIG_EXTENSION;
use fs_atomic_linux::{AllowOverwrite, AtomicFile};
use rustix::fs::sync;
use rustix::mount::{MountFlags, mount};
use sbolt::keys::hierarchy;
use sbolt::keys::storage::save_hierarchy;

use super::pki::Server;
use crate::disk;
use crate::journal::{self, ChangeKind, Entry};

// Mount point for the STATE partition during provisioning.
const MOUNT_POINT: &str = "/run/mnt/state";

/// Mounts the STATE partition and writes all initial configuration and secrets to it.
pub(super) fn init(
    device: &str,
    config: &config::system::Config,
    auth_config: &auth::State,
    server_pki: &Server,
    sb_hierarchy: Option<&hierarchy::Bundle>,
) -> Result<()> {
    std::fs::create_dir_all(MOUNT_POINT)
        .with_context(|| format!("Failed to create mount point {MOUNT_POINT}"))?;

    mount(device, MOUNT_POINT, "btrfs", MountFlags::empty(), None)
        .context("Failed to mount STATE partition")?;

    let config_bytes = config::system::serialize(config).context("Failed to serialize config")?;
    write_file(
        format!("{MOUNT_POINT}/config.{CONFIG_EXTENSION}"),
        config_bytes.as_bytes(),
    )
    .context("Failed to write config")?;

    let root = Path::new(MOUNT_POINT);

    let auth_bytes = auth::serialize(auth_config).context("Failed to serialize auth config")?;
    write_file(root.join(auth::STATE_FILE), auth_bytes.as_bytes())
        .context("Failed to write auth config")?;

    let secrets_dir = auth::secrets_dir_in(root);
    std::fs::create_dir_all(&secrets_dir).context("Failed to create secrets directory")?;

    write_file(auth::ca_cert_path_in(root), server_pki.ca.as_bytes())
        .context("Failed to write CA certificate")?;

    write_secret(auth::ca_key_path_in(root), server_pki.ca_key.as_bytes())
        .context("Failed to write CA key")?;

    write_file(secrets_dir.join("server.crt"), server_pki.cert.as_bytes())
        .context("Failed to write server certificate")?;

    write_secret(secrets_dir.join("server.key"), server_pki.key.as_bytes())
        .context("Failed to write server key")?;

    if let Some(hierarchy) = sb_hierarchy {
        save_hierarchy(hierarchy, &secrets_dir.join("secureboot"))
            .context("Failed to save Secure Boot keys")?;
    }

    let entry = Entry::new("install", "system", ChangeKind::Install);
    if let Err(e) = journal::append(&entry, &config_bytes) {
        eprintln!("Failed to append install journal entry: {e}");
    }

    sync();

    disk::mount::try_unmount(MOUNT_POINT);

    Ok(())
}

fn write_file(path: impl AsRef<Path>, data: &[u8]) -> Result<()> {
    AtomicFile::new(path.as_ref(), AllowOverwrite).write(|file| file.write_all(data))?;

    Ok(())
}

fn write_secret(path: impl AsRef<Path>, data: &[u8]) -> Result<()> {
    AtomicFile::new(path.as_ref(), AllowOverwrite)
        .mode(0o600)
        .write(|file| file.write_all(data))?;

    Ok(())
}
