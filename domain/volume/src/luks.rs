//! LUKS2 formatting, mapping, and teardown for Muak volumes.

use disk::role::Role;

use crate::error::{Result, VolumeError, attempt};

/// Device-mapper path backing the mapping of `role`.
///
/// # Errors
///
/// Returns [`VolumeError::NotEncrypted`] for the ESP.
pub fn mapper_path(role: Role) -> Result<String> {
    require_encrypted(role)?;

    Ok(format!("/dev/mapper/{}", role.dm_name()))
}

/// Formats `device` with a LUKS2 header labelled after `role`.
///
/// # Errors
///
/// Returns [`VolumeError::NotEncrypted`] for the ESP, and
/// [`VolumeError::FormatLuks`] when the header cannot be written.
pub fn format(role: Role, device: &str, key: &[u8]) -> Result<()> {
    require_encrypted(role)?;

    luks2::format(device, key, role.gpt_name())
        .map_err(|source| VolumeError::FormatLuks { role, source })
}

/// Opens `device` as the mapping of `role`.
///
/// # Errors
///
/// Returns [`VolumeError::NotEncrypted`] for the ESP, and
/// [`VolumeError::OpenLuks`] when the mapping cannot be opened.
pub fn open(role: Role, device: &str, key: &[u8]) -> Result<()> {
    require_encrypted(role)?;

    luks2::open(device, role.dm_name(), key)
        .map_err(|source| VolumeError::OpenLuks { role, source })
}

/// Closes the mapping of `role`.
///
/// # Errors
///
/// Returns [`VolumeError::NotEncrypted`] for the ESP, and
/// [`VolumeError::CloseLuks`] when the mapping cannot be closed.
pub fn close(role: Role) -> Result<()> {
    require_encrypted(role)?;

    luks2::close(role.dm_name()).map_err(|source| VolumeError::CloseLuks { role, source })
}

/// Closes the EPHEMERAL then the STATE mapping, attempting both.
///
/// # Errors
///
/// Returns the first close failure after attempting every mapping.
pub fn close_all() -> Result<()> {
    attempt(close(Role::Ephemeral), close(Role::State))
}

/// Rejects the ESP, which has no LUKS2 mapping.
///
/// # Errors
///
/// Returns [`VolumeError::NotEncrypted`] for the ESP.
pub(crate) const fn require_encrypted(role: Role) -> Result<()> {
    match role {
        Role::State | Role::Ephemeral => Ok(()),
        Role::Esp => Err(VolumeError::NotEncrypted { role }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapper_path_names_the_role_mapping() {
        // ARRANGE
        let roles = [Role::State, Role::Ephemeral];

        // ACT
        let paths: Vec<String> = roles
            .into_iter()
            .filter_map(|role| mapper_path(role).ok())
            .collect();

        // ASSERT
        assert_eq!(
            paths,
            ["/dev/mapper/muak-state", "/dev/mapper/muak-ephemeral"]
        );
    }

    #[test]
    fn encrypted_operations_reject_the_esp() {
        // ARRANGE
        let device = "/dev/nonexistent-volume";
        let key = [0x42_u8; 64];

        // ACT
        let results = (
            mapper_path(Role::Esp),
            format(Role::Esp, device, &key),
            open(Role::Esp, device, &key),
            close(Role::Esp),
        );

        // ASSERT
        assert!(matches!(
            results.0,
            Err(VolumeError::NotEncrypted { role: Role::Esp })
        ));
        assert!(matches!(
            results.1,
            Err(VolumeError::NotEncrypted { role: Role::Esp })
        ));
        assert!(matches!(
            results.2,
            Err(VolumeError::NotEncrypted { role: Role::Esp })
        ));
        assert!(matches!(
            results.3,
            Err(VolumeError::NotEncrypted { role: Role::Esp })
        ));
    }
}
