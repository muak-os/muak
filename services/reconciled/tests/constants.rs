//! Default path constant tests.

#[cfg(test)]
mod tests {
    use reconciled::{DEFAULT_RESOURCES_PATH, DEFAULT_SOCKET_PATH};

    #[test]
    fn default_paths_match_the_daemon_contract() {
        // ARRANGE
        let expected_resources = "/run/state/resources.toml";
        let expected_socket = "/run/reconcile/reconciled.sock";

        // ACT
        let resources = DEFAULT_RESOURCES_PATH;
        let socket = DEFAULT_SOCKET_PATH;

        // ASSERT
        assert_eq!(resources, expected_resources);
        assert_eq!(socket, expected_socket);
    }
}
