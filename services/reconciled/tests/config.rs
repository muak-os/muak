//! Configuration lookup and default path tests.

pub mod common;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use reconciled::{
        Config, DEFAULT_DEFINITIONS_DIR, DEFAULT_GRPC_SOCKET_PATH, DEFAULT_SOCKET_PATH,
        DEFAULT_STORE_PATH,
    };

    use crate::common::fixed_clock;

    #[test]
    fn default_paths_match_the_daemon_contract() {
        // ARRANGE
        let expected_socket = "/run/reconcile/reconciled.sock";
        let expected_grpc_socket = "/run/reconcile/reconciled-grpc.sock";
        let expected_definitions = "/run/reconcile/definitions";
        let expected_store = "/run/state/store.toml";

        // ACT
        let config = Config::default();

        // ASSERT
        assert_eq!(DEFAULT_SOCKET_PATH, expected_socket);
        assert_eq!(DEFAULT_GRPC_SOCKET_PATH, expected_grpc_socket);
        assert_eq!(DEFAULT_DEFINITIONS_DIR, expected_definitions);
        assert_eq!(DEFAULT_STORE_PATH, expected_store);
        assert_eq!(config.socket_path, PathBuf::from(expected_socket));
        assert_eq!(config.grpc_socket_path, PathBuf::from(expected_grpc_socket));
        assert_eq!(config.definitions_dir, PathBuf::from(expected_definitions));
        assert_eq!(config.store_path, PathBuf::from(expected_store));
    }

    #[test]
    fn lookup_without_values_uses_defaults() {
        // ARRANGE
        let lookup = |_: &str| -> Option<String> { None };

        // ACT
        let config = Config::from_lookup(lookup).with_clock(fixed_clock);

        // ASSERT
        assert_eq!(config.socket_path, PathBuf::from(DEFAULT_SOCKET_PATH));
        assert_eq!(
            config.grpc_socket_path,
            PathBuf::from(DEFAULT_GRPC_SOCKET_PATH)
        );
        assert_eq!(
            config.definitions_dir,
            PathBuf::from(DEFAULT_DEFINITIONS_DIR)
        );
        assert_eq!(config.store_path, PathBuf::from(DEFAULT_STORE_PATH));
        assert_eq!((config.clock)().get(), 7);
    }

    #[test]
    fn lookup_overrides_and_empty_values_follow_contract() {
        // ARRANGE
        let lookup = |name: &str| match name {
            "MUAK_RECONCILE_SOCKET" => Some(String::from("/tmp/custom/reconciled.sock")),
            "MUAK_RECONCILE_GRPC_SOCKET" => Some(String::from("/tmp/custom/reconciled-grpc.sock")),
            "MUAK_RECONCILE_DEFINITIONS_DIR" => Some(String::from("  ")),
            "MUAK_RECONCILE_STORE" => Some(String::from("/tmp/state/store.toml")),
            _ => None,
        };

        // ACT
        let config = Config::from_lookup(lookup);

        // ASSERT
        assert_eq!(
            config.socket_path,
            PathBuf::from("/tmp/custom/reconciled.sock")
        );
        assert_eq!(
            config.grpc_socket_path,
            PathBuf::from("/tmp/custom/reconciled-grpc.sock")
        );
        assert_eq!(
            config.definitions_dir,
            PathBuf::from(DEFAULT_DEFINITIONS_DIR)
        );
        assert_eq!(config.store_path, PathBuf::from("/tmp/state/store.toml"));
    }

    #[test]
    fn lookup_preserves_non_whitespace_values_verbatim() {
        // ARRANGE
        let lookup = |name: &str| match name {
            "MUAK_RECONCILE_SOCKET" => Some(String::from(" /tmp/custom run/reconciled.sock ")),
            "MUAK_RECONCILE_GRPC_SOCKET" => {
                Some(String::from(" /tmp/custom run/reconciled-grpc.sock "))
            }
            "MUAK_RECONCILE_DEFINITIONS_DIR" => Some(String::from("/tmp/definitions ")),
            "MUAK_RECONCILE_STORE" => Some(String::from("\t/tmp/state/store.toml")),
            _ => None,
        };

        // ACT
        let config = Config::from_lookup(lookup);

        // ASSERT
        assert_eq!(
            config.socket_path,
            PathBuf::from(" /tmp/custom run/reconciled.sock ")
        );
        assert_eq!(
            config.grpc_socket_path,
            PathBuf::from(" /tmp/custom run/reconciled-grpc.sock ")
        );
        assert_eq!(config.definitions_dir, PathBuf::from("/tmp/definitions "));
        assert_eq!(config.store_path, PathBuf::from("\t/tmp/state/store.toml"));
    }

    #[test]
    fn constructor_sets_explicit_paths_and_clock_override() {
        // ARRANGE
        let socket = PathBuf::from("/tmp/run/reconciled.sock");
        let grpc_socket = PathBuf::from("/tmp/run/reconciled-grpc.sock");
        let definitions = PathBuf::from("/tmp/definitions");
        let store = PathBuf::from("/tmp/state/store.toml");

        // ACT
        let config =
            Config::new(&socket, &grpc_socket, &definitions, &store).with_clock(fixed_clock);

        // ASSERT
        assert_eq!(config.socket_path, socket);
        assert_eq!(config.grpc_socket_path, grpc_socket);
        assert_eq!(config.definitions_dir, definitions);
        assert_eq!(config.store_path, store);
        assert_eq!((config.clock)().get(), 7);
    }
}
