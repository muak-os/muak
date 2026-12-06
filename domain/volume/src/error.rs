//! Errors produced by the encrypted volume lifecycle.

use disk::role::Role;
use thiserror::Error;

/// Result alias over [`VolumeError`].
pub type Result<T> = core::result::Result<T, VolumeError>;

/// Failure from the LUKS2, btrfs, or mount lifecycle of a Muak volume.
#[derive(Debug, Error)]
#[expect(
    clippy::module_name_repetitions,
    reason = "VolumeError is the canonical error type"
)]
pub enum VolumeError {
    /// The role is not an encrypted volume.
    #[error("{role:?} is not an encrypted volume")]
    NotEncrypted {
        /// Role rejected by an encrypted volume operation.
        role: Role,
    },

    /// The role has no runtime mount point.
    #[error("{role:?} has no runtime mount point")]
    NotMountable {
        /// Role rejected by a mount operation.
        role: Role,
    },

    /// No partition carries the role.
    #[error("no {role:?} partition found")]
    MissingRole {
        /// Role whose partition is absent.
        role: Role,
    },

    /// The device node does not exist.
    #[error("device does not exist: {device}")]
    MissingDevice {
        /// Device path that is absent.
        device: String,
    },

    /// The device node did not appear in time.
    #[error("device did not appear: {device}")]
    DeviceTimeout {
        /// Device path that never appeared.
        device: String,
    },

    /// The LUKS2 header could not be written.
    #[error("Failed to LUKS format {role:?}")]
    FormatLuks {
        /// Role being formatted.
        role: Role,
        /// Underlying LUKS2 error.
        #[source]
        source: luks2::error::Luks2Error,
    },

    /// The LUKS2 mapping could not be opened.
    #[error("Failed to open LUKS {role:?}")]
    OpenLuks {
        /// Role being opened.
        role: Role,
        /// Underlying LUKS2 error.
        #[source]
        source: luks2::error::Luks2Error,
    },

    /// The LUKS2 mapping could not be closed.
    #[error("Failed to close LUKS {role:?}")]
    CloseLuks {
        /// Role being closed.
        role: Role,
        /// Underlying LUKS2 error.
        #[source]
        source: luks2::error::Luks2Error,
    },

    /// The btrfs filesystem could not be created.
    #[error("Failed to btrfs format {role:?}")]
    FormatBtrfs {
        /// Role being formatted.
        role: Role,
        /// Underlying btrfs error.
        #[source]
        source: btrfs::error::BtrfsError,
    },

    /// The runtime mount point could not be created.
    #[error("Failed to create mount point {path}")]
    MountPoint {
        /// Mount point that could not be created.
        path: String,
        /// Underlying system error.
        #[source]
        source: std::io::Error,
    },

    /// The volume could not be mounted.
    #[error("Failed to mount {role:?} at {mount_point}")]
    Mount {
        /// Role being mounted.
        role: Role,
        /// Mount point that refused the mount.
        mount_point: String,
        /// Underlying system error.
        #[source]
        source: std::io::Error,
    },

    /// The mount point could not be unmounted.
    #[error("Failed to unmount {mount_point}")]
    Unmount {
        /// Mount point that refused the unmount.
        mount_point: String,
        /// Underlying system error.
        #[source]
        source: std::io::Error,
    },

    /// The btrfs quota could not be enabled.
    #[error("Failed to enable btrfs quota on {mount_point}")]
    Quota {
        /// Mount point whose quota failed.
        mount_point: String,
        /// Underlying btrfs error.
        #[source]
        source: btrfs::error::BtrfsError,
    },
}

/// Renders the error and its source chain as one message.
pub(crate) fn describe(error: &VolumeError) -> String {
    let mut message = error.to_string();
    let mut source = core::error::Error::source(error);
    while let Some(error) = source {
        message.push_str(": ");
        message.push_str(&error.to_string());
        source = error.source();
    }
    message
}

/// Runs both attempts, reporting the first failure but never skipping the second.
pub(crate) fn attempt(first: Result<()>, second: Result<()>) -> Result<()> {
    first.and(second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_appends_the_source_chain() {
        // ARRANGE
        let error = VolumeError::Mount {
            role: Role::State,
            mount_point: "/run/state".to_owned(),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        };

        // ACT
        let described = describe(&error);

        // ASSERT
        assert_eq!(
            described,
            "Failed to mount State at /run/state: permission denied"
        );
    }

    #[test]
    fn attempt_reports_the_first_failure() {
        // ARRANGE
        let first = Err(VolumeError::NotEncrypted { role: Role::Esp });
        let second = Err(VolumeError::NotMountable { role: Role::Esp });

        // ACT
        let result = attempt(first, second);

        // ASSERT
        assert!(
            matches!(result, Err(VolumeError::NotEncrypted { role: Role::Esp })),
            "the first failure wins"
        );
    }

    #[test]
    fn attempt_reports_the_second_failure_when_the_first_succeeds() {
        // ARRANGE
        let first = Ok(());
        let second = Err(VolumeError::NotMountable { role: Role::Esp });

        // ACT
        let result = attempt(first, second);

        // ASSERT
        assert!(
            matches!(result, Err(VolumeError::NotMountable { role: Role::Esp })),
            "the second failure surfaces when the first succeeds"
        );
    }
}
