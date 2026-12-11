//! Shared fixtures for the resource command integration tests.

use anyhow::Result;
use reconcile_api::wire::DocumentJson;
use reconcile_core::registry::Registry;
use reconcile_test::Server;
use serde_json::json;

/// Starts a server over the net-resource definitions with no finalizers.
///
/// # Errors
///
/// Returns an error when the server cannot start.
pub(crate) async fn start() -> Result<Server> {
    Server::start(
        Registry::new(net_resource::definition::DEFINITIONS),
        &net_resource::wire::SPECS,
        &net_resource::wire::STATUSES,
        &[],
    )
    .await
}

/// Builds a dummy link document with the requested administrative state.
#[must_use = "the document is passed to the client"]
pub(crate) fn link(name: &str, up: bool) -> DocumentJson {
    DocumentJson {
        api_version: String::from("muak.dev/v1"),
        kind: String::from("Link"),
        name: name.to_owned(),
        spec: json!({ "kind": "dummy", "up": up, "mtu": 1500_u32 }),
    }
}
