//! Link executor handler driving kernel convergence through the reconcile runtime.

use core::future::Future;

use reconcile_runtime::executor::{Handler, StatusUpdate};
use reconcile_runtime::failure::RuntimeError;
use reconcile_runtime::wire::object::Resource;

use crate::app::convert;
use crate::link;
use crate::link::executor::Action;
use crate::link::ports::LinkBackend;

/// Converge handler that adapts a Link backend to the runtime executor loop.
pub struct Converger<B: LinkBackend> {
    backend: B,
}

impl<B: LinkBackend> Converger<B> {
    /// Creates a converger backed by the given kernel backend.
    #[must_use = "the converger must be passed to the runtime"]
    pub const fn new(backend: B) -> Self {
        Self { backend }
    }

    fn converge_now(&mut self, resource: &Resource) -> Result<Option<StatusUpdate>, RuntimeError> {
        let latest = convert::resource(resource)?;
        let action = link::executor::converge(resource.name(), &latest, &mut self.backend)
            .map_err(|error| RuntimeError::Other(error.to_string()))?;

        match action {
            Action::WriteStatus {
                status,
                observed_generation,
                ..
            } => Ok(Some(StatusUpdate {
                observed_generation,
                status: convert::status(&status)?,
            })),
            Action::Noop => Ok(None),
        }
    }
}

impl<B: LinkBackend + Send + 'static> Handler for Converger<B> {
    fn converge(
        &mut self,
        resource: &Resource,
    ) -> impl Future<Output = Result<Option<StatusUpdate>, RuntimeError>> + Send {
        core::future::ready(self.converge_now(resource))
    }
}

#[cfg(test)]
mod tests {
    use reconcile_runtime::executor::Handler as _;
    use reconcile_runtime::failure::RuntimeError;
    use reconcile_runtime::wire::object::Resource;
    use serde_json::{Value, json};

    use super::Converger;
    use crate::link::ports::{LinkBackend as _, LinkObservation};
    use crate::link::testing::{Call, FakeBackend, Fault};

    fn resource_json(status: &Value, deletion_timestamp: Option<u64>) -> Value {
        json!({
            "api_version": "network.muak.dev/v1alpha1",
            "kind": "Link",
            "name": "dummy0",
            "uid": 1_u64,
            "generation": 3_u64,
            "resource_version": 9_u64,
            "observed_generation": 1_u64,
            "deletion_timestamp": deletion_timestamp,
            "finalizers": ["muak.dev/link"],
            "created_at": 1_u64,
            "updated_at": 9_u64,
            "spec": {"type": "dummy", "up": true, "mtu": 1500},
            "status": status
        })
    }

    fn controller_fields() -> Value {
        json!({
            "ready": true,
            "conditions": [{
                "type": "Ready",
                "status": "True",
                "reason": "Ready",
                "message": "link matches spec",
                "observed_generation": 2_u64,
                "last_transition_time": 44_u64
            }]
        })
    }

    fn controller_status() -> Value {
        let mut status = controller_fields();
        let object = status.as_object_mut().unwrap();
        object.insert(String::from("exists"), json!(true));
        object.insert(String::from("admin"), json!(true));
        object.insert(String::from("mtu"), json!(1500_u64));

        status
    }

    #[tokio::test]
    async fn converges_wire_resource_and_preserves_controller_fields() {
        // ARRANGE
        let backend = FakeBackend::new();
        let mut converger = Converger::new(backend);
        let resource = Resource::parse(resource_json(&controller_fields(), None)).unwrap();

        // ACT
        let update = converger.converge(&resource).await.unwrap();

        // ASSERT
        let update = update.expect("missing status update");
        assert_eq!(update.observed_generation, 3);
        assert_eq!(
            update.status,
            json!({
                "ready": true,
                "exists": true,
                "admin": true,
                "mtu": 1500_u64,
                "conditions": [{
                    "type": "Ready",
                    "status": "True",
                    "reason": "Ready",
                    "message": "link matches spec",
                    "observed_generation": 2_u64,
                    "last_transition_time": 44_u64
                }]
            })
        );
        assert_eq!(
            converger.backend.link("dummy0").map(|link| link.exists),
            Some(true)
        );
    }

    #[tokio::test]
    async fn deletion_removes_link_and_omits_mtu() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.ensure_dummy("dummy0").unwrap();
        backend.set_up("dummy0", true).unwrap();
        backend.set_mtu("dummy0", 1500).unwrap();
        let mut converger = Converger::new(backend);
        let resource = Resource::parse(resource_json(&controller_status(), Some(50))).unwrap();

        // ACT
        let update = converger.converge(&resource).await.unwrap();

        // ASSERT
        let update = update.expect("missing deletion status update");
        assert_eq!(update.observed_generation, 3);
        assert_eq!(update.status["exists"], json!(false));
        assert_eq!(update.status["admin"], json!(false));
        assert!(update.status.get("mtu").is_none());
        assert_eq!(update.status["ready"], json!(true));
        assert_eq!(
            update.status["conditions"],
            controller_fields()["conditions"]
        );
        assert_eq!(converger.backend.link("dummy0"), None);
    }

    #[tokio::test]
    async fn backend_failure_returns_error_without_status_update() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.inject_fault(Fault::Observe);
        let mut converger = Converger::new(backend);
        let resource = Resource::parse(resource_json(&controller_fields(), None)).unwrap();

        // ACT
        let result = converger.converge(&resource).await;

        // ASSERT
        assert!(
            matches!(result, Err(RuntimeError::Other(message)) if message.contains("injected Observe failure"))
        );
    }

    #[tokio::test]
    async fn converged_resource_with_matching_status_is_noop() {
        // ARRANGE
        let mut backend = FakeBackend::new();
        backend.insert_link(
            "dummy0",
            LinkObservation {
                exists: true,
                admin: true,
                mtu: Some(1500),
            },
        );
        let mut converger = Converger::new(backend);
        let mut value = resource_json(&controller_status(), None);
        value["observed_generation"] = json!(3_u64);
        let resource = Resource::parse(value).unwrap();

        // ACT
        let update = converger.converge(&resource).await.unwrap();

        // ASSERT
        assert!(update.is_none());
        assert!(!converger.backend.calls().iter().any(|call| matches!(
            call,
            Call::EnsureDummy { .. } | Call::SetMtu { .. } | Call::SetUp { .. }
        )));
    }
}
