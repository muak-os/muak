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
        let definitions = PathBuf::from("/tmp/definitions");
        let store = PathBuf::from("/tmp/state/resources.toml");

        // ACT
        let config = Config::new(&socket, &definitions, &store).with_clock(fixed_clock);

        // ASSERT
        assert_eq!(config.socket_path, socket);
        assert_eq!(config.definitions_dir, definitions);
        assert_eq!(config.store_path, store);
        assert_eq!((config.clock)().get(), 7);
    }

    #[test]
    fn default_uses_production_paths() {
        // ARRANGE

        // ACT
        let config = Config::default();

        // ASSERT
        assert_eq!(
            config.socket_path,
            PathBuf::from("/run/reconcile/reconciled.sock")
        );
        assert_eq!(
            config.definitions_dir,
            PathBuf::from("/run/reconcile/definitions")
        );
        assert_eq!(
            config.store_path,
            PathBuf::from("/run/state/resources.toml")
        );
    }
}
