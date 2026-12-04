//! Boot medium metadata contract for the `/run/boot` directory.

#![warn(missing_docs)]

pub mod error;

use std::path::Path;

use crate::error::MediumError;

/// Directory where the initramfs bridges the booted image metadata.
pub const DIR: &str = "/run/boot";

/// Directory of the boot-image metadata inside the initramfs.
pub const METADATA_DIR: &str = "metadata";

/// Absolute path of the initramfs metadata directory in the stage-1 root.
pub const METADATA_PATH: &str = "/metadata";

/// File name of the profile document inside [`DIR`].
pub const PROFILE_FILE: &str = "profile.toml";

/// File name of the release version inside [`DIR`].
pub const VERSION_FILE: &str = "version";

/// File name of the disk document inside [`DIR`].
pub const DISK_FILE: &str = "disk.toml";

/// Path of the profile document on a booted system.
pub const PROFILE_PATH: &str = "/run/boot/profile.toml";

/// Path of the release version on a booted system.
pub const VERSION_PATH: &str = "/run/boot/version";

/// Path of the disk document on a booted system.
pub const DISK_PATH: &str = "/run/boot/disk.toml";

/// Reads the release version carried by the booted medium.
///
/// # Errors
///
/// Returns an error when the version file is unreadable or holds no content.
pub fn version() -> Result<String, MediumError<'static>> {
    version_from(Path::new(VERSION_PATH))
}

fn version_from(path: &Path) -> Result<String, MediumError<'_>> {
    let raw = std::fs::read_to_string(path).map_err(|cause| MediumError::Read { path, cause })?;
    let version = raw.trim();
    if version.is_empty() {
        return Err(MediumError::Empty { path });
    }

    Ok(version.to_owned())
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn version_reads_trimmed_content() {
        // ARRANGE
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join(VERSION_FILE);
        std::fs::write(&path, "  v1.2.3\n").expect("write version");

        // ACT
        let version = version_from(&path).expect("version");

        // ASSERT
        assert_eq!(version, "v1.2.3");
    }

    #[test]
    fn empty_version_is_an_error() {
        // ARRANGE
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join(VERSION_FILE);
        std::fs::write(&path, " \n").expect("write version");

        // ACT
        let error = version_from(&path).expect_err("empty version must be an error");

        // ASSERT
        let message = error.to_string();
        assert!(message.contains("booted version"), "{message}");
        assert!(message.contains(&path.display().to_string()), "{message}");
    }

    #[test]
    fn missing_version_is_an_error() {
        // ARRANGE
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join(VERSION_FILE);

        // ACT
        let error = version_from(&path).expect_err("missing version must be an error");

        // ASSERT
        let message = error.to_string();
        assert!(message.contains("booted version"), "{message}");
        assert!(message.contains(&path.display().to_string()), "{message}");
    }

    #[test]
    fn path_constants_match_dir_and_file_names() {
        // ARRANGE
        let pairs = [
            (PROFILE_PATH, PROFILE_FILE),
            (VERSION_PATH, VERSION_FILE),
            (DISK_PATH, DISK_FILE),
        ];

        // ACT / ASSERT
        for (path, file) in pairs {
            assert_eq!(path, format!("{DIR}/{file}"));
        }
        assert_eq!(METADATA_PATH, format!("/{METADATA_DIR}"));
    }
}
