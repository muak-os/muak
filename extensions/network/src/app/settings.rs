//! Runtime settings for the network extension binaries.

use std::ffi::OsStr;
use std::path::PathBuf;

use reconcile_client::{DEFAULT_SOCKET_PATH, SOCKET_ENV};

/// API version of the Link kind.
pub(crate) const LINK_API_VERSION: &str = "network.muak.dev/v1alpha1";

/// Kind name watched by the network controller and executor.
pub(crate) const LINK_KIND: &str = "Link";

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

    use reconcile_client::DEFAULT_SOCKET_PATH;

    use super::resolve_socket;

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
