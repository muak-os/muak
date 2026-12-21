//! Configuration constructor tests.

pub mod common;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use reconciled::Config;

    use crate::common::fixed_clock;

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
