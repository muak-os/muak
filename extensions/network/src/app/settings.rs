//! Runtime settings for the network extension binaries.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Default reconcile API Unix socket path.
pub(crate) const DEFAULT_SOCKET: &str = "/run/reconcile/reconciled.sock";

/// API version of the Link kind.
pub(crate) const LINK_API_VERSION: &str = "network.muak.dev/v1alpha1";

/// Kind name watched by the network controller and executor.
pub(crate) const LINK_KIND: &str = "Link";

/// Environment variable overriding the reconcile API Unix socket path.
pub(crate) const SOCKET_ENV: &str = "MUAK_RECONCILE_SOCKET";

/// Returns the configured reconcile API socket path.
#[must_use = "the socket path must be used to connect"]
pub(crate) fn socket_path() -> PathBuf {
    resolve_socket(std::env::var_os(SOCKET_ENV).as_deref())
}

/// Returns the current Unix epoch time in milliseconds.
#[must_use = "the timestamp must be recorded in a condition"]
pub(crate) fn now_ms() -> u64 {
    epoch_ms(SystemTime::now())
}

fn resolve_socket(value: Option<&OsStr>) -> PathBuf {
    value
        .filter(|value| !value.is_empty())
        .map_or_else(|| PathBuf::from(DEFAULT_SOCKET), PathBuf::from)
}

fn epoch_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |duration| {
        u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::ffi::OsStr;
    use std::path::PathBuf;
    use std::time::UNIX_EPOCH;

    use super::{DEFAULT_SOCKET, epoch_ms, resolve_socket};

    #[test]
    fn resolves_default_and_custom_socket_paths() {
        // ARRANGE
        let empty = OsStr::new("");
        let custom = OsStr::new("/tmp/reconcile.sock");

        // ACT
        let missing = resolve_socket(None);
        let blank = resolve_socket(Some(empty));
        let configured = resolve_socket(Some(custom));

        // ASSERT
        assert_eq!(missing, PathBuf::from(DEFAULT_SOCKET));
        assert_eq!(blank, PathBuf::from(DEFAULT_SOCKET));
        assert_eq!(configured, PathBuf::from("/tmp/reconcile.sock"));
    }

    #[test]
    fn converts_system_time_to_epoch_milliseconds() {
        // ARRANGE
        let after = UNIX_EPOCH + Duration::from_millis(1234);
        let before = UNIX_EPOCH - Duration::from_millis(1);

        // ACT
        let positive = epoch_ms(after);
        let negative = epoch_ms(before);

        // ASSERT
        assert_eq!(positive, 1234);
        assert_eq!(negative, 0);
    }
}
