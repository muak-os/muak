//! Configuration default path and constructor tests.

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
