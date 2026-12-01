use std::fs::File;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use esp::path::validate_relative;
use fs_atomic_linux::{AllowOverwrite, AtomicFile, AtomicSlot, Outcome};
use rustix::fs::{statvfs, sync};

use crate::disk;

const HEADROOM: u64 = 1024 * 1024;

/// Mount point for the EFI partition during deployment.
pub(crate) const MOUNT_POINT: &str = "/run/mnt/efi";

/// Mounts the EFI partition at [`MOUNT_POINT`].
pub(crate) fn mount(efi_device: &str) -> Result<()> {
    if !Path::new(efi_device).exists() {
        bail!("EFI device {efi_device} does not exist");
    }

    disk::mount::efi(efi_device, MOUNT_POINT)
}

/// Syncs filesystem buffers and unmounts the EFI partition.
pub(crate) fn unmount() {
    sync();
    disk::mount::try_unmount(MOUNT_POINT);
}

/// Prepares the destination path for an atomic EFI write.
///
/// # Errors
///
/// Returns an error when `relative_path` is invalid or its parent directories cannot be created.
pub(crate) fn prepare(esp_root: &Path, relative_path: &str) -> Result<PathBuf> {
    validate_relative(relative_path)?;
    let dest = esp_root.join(relative_path);
    create_parents(&dest)?;

    Ok(dest)
}

/// Atomically copies bytes from `reader` into a file at `relative_path` under `esp_root`.
///
/// # Errors
///
/// Returns an error when the path is invalid, the ESP lacks free space, or the kernel does not support
/// `renameat2(RENAME_EXCHANGE)` on vfat (Linux before 6.0).
pub(crate) fn write_file(
    esp_root: &Path,
    relative_path: &str,
    size: u64,
    reader: &mut dyn Read,
) -> Result<()> {
    validate_relative(relative_path)?;
    let dest = esp_root.join(relative_path);
    create_parents(&dest)?;
    preflight(esp_root, size)?;

    AtomicSlot::new(&dest).write_stream(size, reader)?;

    Ok(())
}

/// Restores the previous file at `relative_path` from its backup on the ESP.
pub(crate) fn restore_previous(esp_root: &Path, relative_path: &str) -> Result<()> {
    validate_relative(relative_path)?;
    let dest = esp_root.join(relative_path);

    if let Outcome::Restored = AtomicSlot::new(&dest).restore_previous()? {
        kmsg::warn!("Restored previous EFI boot file {}", dest.display());
    }

    Ok(())
}

/// Removes the backup of `relative_path` now that the commit is complete.
pub(crate) fn discard_previous(esp_root: &Path, relative_path: &str) -> Result<()> {
    validate_relative(relative_path)?;
    let dest = esp_root.join(relative_path);

    if let Outcome::Discarded = AtomicSlot::new(&dest).discard_previous()? {
        kmsg::info!("Discarded EFI boot backup {}", dest.display());
    }

    Ok(())
}

/// Returns the path of the backup `relative_path` had before its last replacement.
pub(crate) fn backup_path(esp_root: &Path, relative_path: &str) -> PathBuf {
    AtomicSlot::new(&esp_root.join(relative_path)).previous_path()
}

/// Extracts a streaming tar archive onto the ESP.
pub(crate) fn extract_tar(esp_root: &Path, reader: &mut dyn Read) -> Result<()> {
    let mut archive = tar::Archive::new(reader);
    for entry in archive.entries().context("iterate tar entries")? {
        let mut entry = entry.context("read tar entry")?;
        let path = entry.path().context("read tar entry path")?;
        let dest = esp_root.join(path.as_ref());
        create_parents(&dest)?;
        let mut file =
            File::create(&dest).with_context(|| format!("Failed to create {}", dest.display()))?;
        std::io::copy(&mut entry, &mut file)
            .with_context(|| format!("Failed to write {}", dest.display()))?;
    }

    Ok(())
}

/// Atomically writes `data` to a file at `relative_path` under `esp_root`.
pub(crate) fn write_bytes(esp_root: &Path, relative_path: &str, data: &[u8]) -> Result<()> {
    validate_relative(relative_path)?;
    let dest = esp_root.join(relative_path);
    create_parents(&dest)?;

    AtomicFile::new(&dest, AllowOverwrite).write(|file| file.write_all(data))?;

    Ok(())
}

fn create_parents(dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).with_context(|| {
            format!("Failed to create parent directories for {}", dest.display())
        })?;
    }

    Ok(())
}

fn preflight(esp_root: &Path, required: u64) -> Result<()> {
    let stat =
        statvfs(esp_root).with_context(|| format!("Failed to stat {}", esp_root.display()))?;
    let block = if stat.f_frsize > 0 {
        stat.f_frsize
    } else {
        stat.f_bsize
    };
    let free = stat.f_bavail.saturating_mul(block);
    let needed = required.saturating_add(HEADROOM);
    if free < needed {
        bail!(
            "Not enough free space on {}: need {} bytes, {} available",
            esp_root.display(),
            needed,
            free
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_rejects_nonexistent_device() {
        // ACT
        let result = mount("/nonexistent/efi");

        // ASSERT
        assert!(result.is_err());
    }

    #[test]
    fn write_file_rejects_parent_traversal() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let data = b"uki";
        let mut reader: &[u8] = data;

        // ACT
        let result = write_file(
            dir.path(),
            "../escape",
            u64::try_from(data.len()).unwrap_or(0),
            &mut reader,
        );

        // ASSERT
        assert!(result.is_err());
    }

    #[test]
    fn write_file_copies_all_bytes() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let data = b"hello from efi write";
        let mut reader: &[u8] = data;

        // ACT
        write_file(
            dir.path(),
            "test.bin",
            u64::try_from(data.len()).unwrap_or(0),
            &mut reader,
        )
        .expect("write_file must succeed");

        // ASSERT
        assert_eq!(
            std::fs::read(dir.path().join("test.bin")).expect("file must exist"),
            data
        );
    }

    #[test]
    fn write_file_rejects_early_eof() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let mut reader: &[u8] = b"short";

        // ACT
        let result = write_file(dir.path(), "partial.bin", 100, &mut reader);

        // ASSERT
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("short read"));
    }

    #[test]
    fn write_file_rejects_impossible_size() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let boot = dir.path().join("EFI/BOOT/BOOTX64.EFI");
        std::fs::create_dir_all(boot.parent().expect("boot path must have a parent"))
            .expect("boot directory must be created");
        std::fs::write(&boot, b"old").expect("live boot file must be written");
        let mut reader: &[u8] = b"new";

        // ACT
        let result = write_file(dir.path(), "EFI/BOOT/BOOTX64.EFI", u64::MAX, &mut reader);

        // ASSERT
        assert!(result.is_err(), "an impossible size must fail preflight");
        assert_eq!(
            std::fs::read(&boot).expect("live file must survive"),
            b"old",
            "the live file must stay untouched"
        );
        assert!(
            !dir.path().join("EFI/BOOT/BOOTX64.EFI.new").exists(),
            "no temporary sibling must be created"
        );
    }

    #[test]
    fn write_file_keeps_previous_and_restores_it() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let path = "EFI/BOOT/BOOTX64.EFI";
        let mut first: &[u8] = b"one";
        let mut second: &[u8] = b"two";

        // ACT
        write_file(dir.path(), path, 3, &mut first).expect("first write must succeed");
        write_file(dir.path(), path, 3, &mut second).expect("second write must succeed");

        // ASSERT
        assert_eq!(
            std::fs::read(dir.path().join(path)).expect("live file must exist"),
            b"two"
        );
        let backup = backup_path(dir.path(), path);
        assert_eq!(
            std::fs::read(&backup).expect("backup must exist"),
            b"one",
            "the replaced version must be kept as a backup"
        );

        // ACT
        restore_previous(dir.path(), path).expect("restore must succeed");

        // ASSERT
        assert_eq!(
            std::fs::read(dir.path().join(path)).expect("live file must exist"),
            b"one",
            "the restore must bring the previous bytes back"
        );
        assert!(!backup.exists(), "the restore must consume the backup");
    }

    #[test]
    fn discard_previous_after_two_writes() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let path = "EFI/BOOT/BOOTX64.EFI";
        let mut first: &[u8] = b"one";
        let mut second: &[u8] = b"two";
        write_file(dir.path(), path, 3, &mut first).expect("first write must succeed");
        write_file(dir.path(), path, 3, &mut second).expect("second write must succeed");

        // ACT
        discard_previous(dir.path(), path).expect("discard must succeed");

        // ASSERT
        assert_eq!(
            std::fs::read(dir.path().join(path)).expect("live file must exist"),
            b"two",
            "the discard must leave the live file in place"
        );
        assert!(
            !backup_path(dir.path(), path).exists(),
            "the discard must remove the backup"
        );
    }

    #[test]
    fn restore_and_discard_without_previous_are_ok() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let path = "EFI/BOOT/BOOTX64.EFI";
        let mut reader: &[u8] = b"one";
        write_file(dir.path(), path, 3, &mut reader).expect("write must succeed");

        // ACT
        let restored = restore_previous(dir.path(), path);
        let discarded = discard_previous(dir.path(), path);

        // ASSERT
        assert!(
            restored.is_ok(),
            "a restore without a previous file must be a no-op"
        );
        assert!(
            discarded.is_ok(),
            "a discard without a previous file must be a no-op"
        );
        assert_eq!(
            std::fs::read(dir.path().join(path)).expect("live file must exist"),
            b"one",
            "no-ops must leave the live file untouched"
        );
        assert!(
            !backup_path(dir.path(), path).exists(),
            "no backup must be created"
        );
    }

    #[test]
    fn write_bytes_does_not_keep_previous() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let path = "EFI/BOOT/BOOTX64.EFI";
        write_bytes(dir.path(), path, b"one").expect("first write must succeed");
        write_bytes(dir.path(), path, b"two").expect("second write must succeed");

        // ACT
        let live = std::fs::read(dir.path().join(path)).expect("live file must exist");

        // ASSERT
        assert_eq!(live, b"two");
        assert!(
            !backup_path(dir.path(), path).exists(),
            "an AtomicFile overwrite must not keep a backup"
        );
    }

    #[test]
    fn extract_tar_writes_files() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");
        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            let mut header = tar::Header::new_gnu();
            header.set_path("EFI/BOOT/BOOTX64.EFI").unwrap();
            header.set_size(3);
            header.set_mode(0o644);
            builder
                .append_data(&mut header, "EFI/BOOT/BOOTX64.EFI", &mut &b"uki"[..])
                .unwrap();
            let mut header = tar::Header::new_gnu();
            header.set_path("config.txt").unwrap();
            header.set_size(6);
            header.set_mode(0o644);
            builder
                .append_data(&mut header, "config.txt", &mut &b"config"[..])
                .unwrap();
            builder.finish().unwrap();
        }

        // ACT
        let mut reader = tar_bytes.as_slice();
        extract_tar(dir.path(), &mut reader).expect("extract_tar must succeed");

        // ASSERT
        assert_eq!(
            std::fs::read(dir.path().join("EFI/BOOT/BOOTX64.EFI")).expect("uki must exist"),
            b"uki"
        );
        assert_eq!(
            std::fs::read(dir.path().join("config.txt")).expect("config must exist"),
            b"config"
        );
    }

    #[test]
    fn write_bytes_writes_file() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");

        // ACT
        write_bytes(dir.path(), "luks", b"secret-key").expect("write_bytes must succeed");

        // ASSERT
        assert_eq!(
            std::fs::read(dir.path().join("luks")).expect("luks file must exist"),
            b"secret-key"
        );
    }

    #[test]
    fn prepare_creates_parent_directories() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");

        // ACT
        let dest = prepare(dir.path(), "EFI/BOOT/BOOTX64.EFI").expect("prepare must succeed");

        // ASSERT
        assert!(dest.starts_with(dir.path()));
        assert!(
            dest.parent().expect("dest must have a parent").is_dir(),
            "parent directories must be created"
        );
    }

    #[test]
    fn prepare_rejects_parent_traversal() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("temp dir must be created");

        // ACT
        let result = prepare(dir.path(), "../escape");

        // ASSERT
        assert!(result.is_err(), "parent traversal must be rejected");
    }
}
