//! Resolution of the configured disk target to kernel device paths.

use anyhow::{Context as _, Result};
use blockdev::model::Disk;
use config::system::disk::Target;

use super::{list_disks, select};

/// Device path resolved from the configured system disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Targets {
    /// Kernel device path of the system disk.
    pub system: String,
}

/// Resolves the configured disk target against one inventory snapshot.
pub(crate) fn resolve_with(target: &Target<'_>, disks: &[Disk]) -> Result<Targets> {
    Ok(Targets {
        system: resolve_device(target, disks)?,
    })
}

/// Resolves only the configured system disk to its kernel device path.
pub(crate) async fn resolve_system(target: &Target<'_>) -> Result<String> {
    let disks = list_disks().await?;

    resolve_device(target, &disks)
}

fn resolve_device(target: &Target<'_>, disks: &[Disk]) -> Result<String> {
    match *target {
        Target::Device(path) => canonical_device(path),
        Target::Matchers(_) => resolve_selector(target, disks),
    }
}

fn resolve_selector(target: &Target<'_>, disks: &[Disk]) -> Result<String> {
    let disk = select::resolve(target, disks)?;

    Ok(disk.path().to_string_lossy().into_owned())
}

fn canonical_device(path: &str) -> Result<String> {
    let canonical =
        std::fs::canonicalize(path).with_context(|| format!("disk device '{path}' not found"))?;
    let name = canonical
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("disk device '{path}' has no file name"))?;

    Ok(format!("/dev/{name}"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use config::system::disk::Selector;

    use super::*;

    fn disk(name: &str, serial: &str) -> Disk {
        Disk::new(
            name.to_owned(),
            PathBuf::from(format!("/dev/{name}")),
            0,
            name.to_owned(),
        )
        .with_serial(Some(serial.to_owned()))
    }

    #[test]
    fn canonical_device_returns_dev_kernel_name() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("temp dir");
        std::fs::write(dir.path().join("sda"), b"").expect("device file");
        let link = dir.path().join("disk");
        std::os::unix::fs::symlink(dir.path().join("sda"), &link).expect("symlink");

        // ACT
        let device = canonical_device(link.to_str().expect("utf8 path")).expect("canonical");

        // ASSERT
        assert_eq!(device, "/dev/sda");
    }

    #[test]
    fn canonical_device_errors_on_missing_path() {
        // ARRANGE
        let path = "/nonexistent/muak-disk";

        // ACT
        let error = canonical_device(path).unwrap_err();

        // ASSERT
        assert!(error.to_string().contains("not found"), "{error}");
    }

    #[test]
    fn target_conversion_rejects_an_empty_selector() {
        // ARRANGE
        let selector = Selector::default();

        // ACT
        let error = Target::try_from(&selector).unwrap_err();

        // ASSERT
        assert!(
            error
                .to_string()
                .contains("requires a device or at least one matcher"),
            "{error}"
        );
    }

    #[test]
    fn resolve_with_resolves_a_device_target() {
        // ARRANGE
        let dir = tempfile::TempDir::new().expect("temp dir");
        std::fs::write(dir.path().join("sda"), b"").expect("device file");
        let system_link = dir.path().join("system");
        std::os::unix::fs::symlink(dir.path().join("sda"), &system_link).expect("system link");
        let selector = Selector::device(system_link.to_str().expect("utf8"));
        let target = Target::try_from(&selector).expect("device target");

        // ACT
        let targets = resolve_with(&target, &[]).expect("system disk");

        // ASSERT
        assert_eq!(targets.system, "/dev/sda");
    }

    #[test]
    fn resolve_with_uses_the_given_snapshot() {
        // ARRANGE
        let disks = vec![disk("sda", "SN123")];
        let selector = Selector {
            serial: Some("SN123".to_owned()),
            ..Selector::default()
        };
        let target = Target::try_from(&selector).expect("matcher target");

        // ACT
        let targets = resolve_with(&target, &disks).expect("targets");

        // ASSERT
        assert_eq!(targets.system, "/dev/sda");
    }

    #[test]
    fn selector_resolution_uses_fake_disks() {
        // ARRANGE
        let disks = vec![disk("sda", "SN123"), disk("sdb", "SN456")];
        let selector = Selector {
            serial: Some("SN456".to_owned()),
            ..Selector::default()
        };
        let target = Target::try_from(&selector).expect("matcher target");

        // ACT
        let path = resolve_selector(&target, &disks).expect("selector path");

        // ASSERT
        assert_eq!(path, "/dev/sdb");
    }
}
