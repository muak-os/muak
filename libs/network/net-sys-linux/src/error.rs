//! Error type and shared result alias.

use thiserror::Error;

/// Errors reported by the Linux network primitives.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
#[derive(Debug, Error)]
pub enum NetSysError {
    /// The device name is empty or does not fit the interface name buffer.
    #[error("device name must be non empty and shorter than IFNAMSIZ")]
    InvalidName,
    /// The device name length does not fit the `socklen_t` range.
    #[error("device name length exceeds socklen_t range")]
    InvalidNameLength,
    /// The named link does not exist in the kernel.
    #[error("link {0} does not exist")]
    NotFound(netmodel::Name),
    /// An operating system call failed.
    #[error("net sys operation failed: {0}")]
    Io(#[from] std::io::Error),
}

impl From<NetSysError> for std::io::Error {
    fn from(error: NetSysError) -> Self {
        match error {
            NetSysError::InvalidName => std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "device name must be non empty and shorter than IFNAMSIZ",
            ),
            NetSysError::InvalidNameLength => std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "device name length exceeds socklen_t range",
            ),
            NetSysError::NotFound(name) => std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("link {name} does not exist"),
            ),
            NetSysError::Io(source) => source,
        }
    }
}

/// Shared result type for Linux network primitive operations.
pub type Result<T> = core::result::Result<T, NetSysError>;

#[cfg(test)]
mod tests {
    use rustix::io::Errno;

    use super::*;

    #[test]
    fn invalid_name_converts_to_invalid_input() {
        // ARRANGE
        let error = NetSysError::InvalidName;

        // ACT
        let error = std::io::Error::from(error);

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            "device name must be non empty and shorter than IFNAMSIZ"
        );
    }

    #[test]
    fn invalid_name_length_converts_to_invalid_input() {
        // ARRANGE
        let error = NetSysError::InvalidNameLength;

        // ACT
        let error = std::io::Error::from(error);

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            "device name length exceeds socklen_t range"
        );
    }

    #[test]
    fn not_found_converts_to_a_not_found_error() {
        // ARRANGE
        let name = netmodel::Name::new("nomissing0").expect("valid name");

        // ACT
        let error = std::io::Error::from(NetSysError::NotFound(name));

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(error.to_string(), "link nomissing0 does not exist");
    }

    #[test]
    fn io_conversion_keeps_the_source_kind() {
        // ARRANGE
        let error = NetSysError::Io(std::io::Error::from_raw_os_error(
            Errno::PERM.raw_os_error(),
        ));

        // ACT
        let error = std::io::Error::from(error);

        // ASSERT
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    }
}
