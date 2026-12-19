//! Runtime settings for the network reconcile binaries.

use std::ffi::OsStr;
use std::path::PathBuf;

const SOCKET_ENV: &str = "MUAK_RECONCILE_SOCKET";
const DEFAULT_SOCKET_PATH: &str = "/run/reconcile/reconciled.sock";

/// Returns the configured reconcile API socket path.
#[must_use = "the socket path must be used to connect"]
pub(crate) fn socket_path() -> PathBuf {
    resolve_socket(std::env::var_os(SOCKET_ENV).as_deref())
}

/// Returns the current Unix epoch time in milliseconds.
#[must_use = "the timestamp must be recorded in a condition"]
pub(crate) fn now_ms() -> u64 {
    reconcile_core::clock::epoch_ms(std::time::SystemTime::now())
}

fn resolve_socket(value: Option<&OsStr>) -> PathBuf {
    value
        .filter(|value| !value.is_empty())
        .map_or_else(|| PathBuf::from(DEFAULT_SOCKET_PATH), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use super::{DEFAULT_SOCKET_PATH, resolve_socket};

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
        assert_eq!(missing, PathBuf::from(DEFAULT_SOCKET_PATH));
        assert_eq!(blank, PathBuf::from(DEFAULT_SOCKET_PATH));
        assert_eq!(configured, PathBuf::from("/tmp/reconcile.sock"));
    }
}
