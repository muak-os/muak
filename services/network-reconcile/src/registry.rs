//! Registry mapping supported kind selectors to controller and executor handlers.

use reconcile_runtime::controller::{Context, Handler as ControllerHandler, Outcome};
use reconcile_runtime::executor::{Handler as ExecutorHandler, StatusUpdate};
use reconcile_runtime::failure::RuntimeError;
use reconcile_runtime::wire::object::Resource;

use crate::app::controller::Reconciler;
use crate::app::executor::Converger;
use crate::backend::rtnetlink::NetlinkBackend;

const LINK: Selector = Selector::new("network.muak.dev/v1alpha1", "Link");
const LINK_SELECTORS: &[Selector] = &[LINK];

/// Selector identifying one supported `(api_version, kind)` pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selector {
    api_version: &'static str,
    kind: &'static str,
}

impl Selector {
    /// Creates a selector for an API version and kind pair.
    #[must_use = "the selector must be registered or matched"]
    pub const fn new(api_version: &'static str, kind: &'static str) -> Self {
        Self { api_version, kind }
    }

    /// Returns the API version accepted by this selector.
    #[must_use = "the API version is required for catalog resolution"]
    pub const fn api_version(&self) -> &'static str {
        self.api_version
    }

    /// Returns the kind accepted by this selector.
    #[must_use = "the kind is required for catalog resolution"]
    pub const fn kind(&self) -> &'static str {
        self.kind
    }

    /// Returns whether a resource API version and kind match this selector.
    #[must_use = "the match result decides handler dispatch"]
    pub fn matches(&self, api_version: &str, kind: &str) -> bool {
        self.api_version == api_version && self.kind == kind
    }
}

struct Registration<H> {
    selectors: &'static [Selector],
    handler: H,
}

impl<H> Registration<H> {
    const fn new(selectors: &'static [Selector], handler: H) -> Self {
        Self { selectors, handler }
    }

    fn matches(&self, resource: &Resource) -> bool {
        self.selectors
            .iter()
            .any(|selector| selector.matches(resource.api_version(), resource.kind()))
    }
}

/// Dispatcher routing wire resources by registered selector and handler pairs.
pub struct Dispatcher<H, const N: usize> {
    role: &'static str,
    entries: [Registration<H>; N],
}

impl<H, const N: usize> Dispatcher<H, N> {
    const fn new(role: &'static str, entries: [Registration<H>; N]) -> Self {
        Self { role, entries }
    }

    /// Returns every selector registered with this dispatcher in registration order.
    #[must_use = "the selectors must be resolved or inspected"]
    pub fn selectors(&self) -> impl Iterator<Item = Selector> + '_ {
        self.entries
            .iter()
            .flat_map(|entry| entry.selectors.iter().copied())
    }

    fn route_mut(&mut self, resource: &Resource) -> Result<&mut Registration<H>, RuntimeError> {
        self.entries
            .iter_mut()
            .find(|entry| entry.matches(resource))
            .ok_or_else(|| unsupported(self.role, resource))
    }
}

impl<H: ControllerHandler, const N: usize> ControllerHandler for Dispatcher<H, N> {
    async fn reconcile<'a>(
        &'a mut self,
        resource: Resource,
        context: Context<'a>,
    ) -> Result<Outcome, RuntimeError> {
        let entry = self.route_mut(&resource)?;
        entry.handler.reconcile(resource, context).await
    }
}

impl<H: ExecutorHandler, const N: usize> ExecutorHandler for Dispatcher<H, N> {
    async fn converge(
        &mut self,
        resource: &Resource,
    ) -> Result<Option<StatusUpdate>, RuntimeError> {
        let entry = self.route_mut(resource)?;
        entry.handler.converge(resource).await
    }
}

/// Controller handler variants registered for dispatch by selector.
pub enum Controller {
    /// Link controller handler.
    Link(Reconciler),
}

impl ControllerHandler for Controller {
    async fn reconcile<'a>(
        &'a mut self,
        resource: Resource,
        context: Context<'a>,
    ) -> Result<Outcome, RuntimeError> {
        let Self::Link(ref mut handler) = *self;
        handler.reconcile(resource, context).await
    }
}

/// Executor handler variants registered for dispatch by selector.
pub enum Executor {
    /// Link executor handler.
    Link(Converger<NetlinkBackend>),
}

impl ExecutorHandler for Executor {
    async fn converge(
        &mut self,
        resource: &Resource,
    ) -> Result<Option<StatusUpdate>, RuntimeError> {
        let Self::Link(ref mut handler) = *self;
        handler.converge(resource).await
    }
}

/// Creates the controller dispatcher with every registered controller handler.
#[must_use = "the dispatcher must be passed to the controller runtime"]
pub const fn controller() -> Dispatcher<Controller, 1> {
    Dispatcher::new(
        "controller",
        [Registration::new(
            LINK_SELECTORS,
            Controller::Link(Reconciler::new()),
        )],
    )
}

/// Creates the executor dispatcher with every registered executor handler.
#[must_use = "the dispatcher must be passed to the executor runtime"]
pub const fn executor(backend: NetlinkBackend) -> Dispatcher<Executor, 1> {
    Dispatcher::new(
        "executor",
        [Registration::new(
            LINK_SELECTORS,
            Executor::Link(Converger::new(backend)),
        )],
    )
}

fn unsupported(role: &str, resource: &Resource) -> RuntimeError {
    RuntimeError::Other(format!(
        "no {role} handler registered for {}/{}",
        resource.api_version(),
        resource.kind()
    ))
}

#[cfg(test)]
mod tests {
    use reconcile_runtime::controller::{Context, Handler as ControllerHandler, Outcome};
    use reconcile_runtime::executor::{Handler as ExecutorHandler, StatusUpdate};
    use reconcile_runtime::failure::RuntimeError;
    use reconcile_runtime::wire::object::Resource;
    use serde_json::json;

    use super::{Dispatcher, Registration, Selector, controller, executor};
    use crate::backend::rtnetlink::NetlinkBackend;

    const FIRST: Selector = Selector::new("test.example/v1", "First");
    const SECOND: Selector = Selector::new("test.example/v1", "Second");
    const THIRD: Selector = Selector::new("test.example/v2", "Third");
    const FIRST_SECOND: &[Selector] = &[FIRST, SECOND];
    const THIRD_ONLY: &[Selector] = &[THIRD];

    struct TestController {
        id: &'static str,
    }

    impl ControllerHandler for TestController {
        fn reconcile<'a>(
            &'a mut self,
            _resource: Resource,
            _context: Context<'a>,
        ) -> impl Future<Output = Result<Outcome, RuntimeError>> + Send + 'a {
            core::future::ready(Ok(Outcome::Done))
        }
    }

    struct TestExecutor {
        id: &'static str,
    }

    impl ExecutorHandler for TestExecutor {
        fn converge(
            &mut self,
            resource: &Resource,
        ) -> impl Future<Output = Result<Option<StatusUpdate>, RuntimeError>> + Send {
            core::future::ready(Ok(Some(StatusUpdate {
                observed_generation: resource.generation(),
                status: json!({ "handler": self.id }),
            })))
        }
    }

    fn link_resource() -> Resource {
        Resource::parse(json!({
            "api_version": "network.muak.dev/v1alpha1",
            "kind": "Link",
            "name": "dummy0",
            "uid": 1_u64,
            "generation": 2_u64,
            "resource_version": 3_u64,
            "observed_generation": 1_u64,
            "finalizers": [],
            "spec": {"type": "dummy", "up": true, "mtu": 1500},
            "status": {}
        }))
        .unwrap()
    }

    fn selector_resource(selector: Selector, name: &str) -> Resource {
        Resource::parse(json!({
            "api_version": selector.api_version(),
            "kind": selector.kind(),
            "name": name,
            "uid": 7_u64,
            "generation": 4_u64,
            "resource_version": 5_u64,
            "observed_generation": 3_u64,
            "finalizers": [],
            "spec": {},
            "status": {}
        }))
        .unwrap()
    }

    #[test]
    fn production_controller_exposes_registered_selector() {
        // ARRANGE
        let controller = controller();

        // ACT
        let selectors: Vec<_> = controller.selectors().collect();

        // ASSERT
        assert_eq!(selectors.len(), 1);
        assert_eq!(selectors[0].api_version(), "network.muak.dev/v1alpha1");
        assert_eq!(selectors[0].kind(), "Link");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn production_executor_exposes_registered_selector() {
        // ARRANGE
        let backend = NetlinkBackend::new().unwrap();

        // ACT
        let executor = executor(backend);
        let selectors: Vec<_> = executor.selectors().collect();

        // ASSERT
        assert_eq!(selectors.len(), 1);
        assert_eq!(selectors[0].api_version(), "network.muak.dev/v1alpha1");
        assert_eq!(selectors[0].kind(), "Link");
    }

    #[test]
    fn controller_dispatcher_routes_multiple_selectors_and_handlers() {
        // ARRANGE
        let mut controller = Dispatcher::new(
            "controller",
            [
                Registration::new(FIRST_SECOND, TestController { id: "first" }),
                Registration::new(THIRD_ONLY, TestController { id: "second" }),
            ],
        );
        let first = selector_resource(FIRST, "first0");
        let second = selector_resource(SECOND, "second0");
        let third = selector_resource(THIRD, "third0");
        let mut unknown_value = first.value().clone();
        unknown_value["kind"] = json!("Unknown");
        let unknown = Resource::parse(unknown_value).unwrap();

        // ACT
        let first_route = controller
            .route_mut(&first)
            .map(|entry| entry.handler.id)
            .unwrap();
        let second_route = controller
            .route_mut(&second)
            .map(|entry| entry.handler.id)
            .unwrap();
        let third_route = controller
            .route_mut(&third)
            .map(|entry| entry.handler.id)
            .unwrap();
        let selectors: Vec<_> = controller.selectors().collect();
        let unknown_error = controller.route_mut(&unknown).err().unwrap();

        // ASSERT
        assert_eq!(first_route, "first");
        assert_eq!(second_route, "first");
        assert_eq!(third_route, "second");
        assert_eq!(selectors, [FIRST, SECOND, THIRD]);
        assert!(matches!(
            unknown_error,
            RuntimeError::Other(message)
                if message == "no controller handler registered for test.example/v1/Unknown"
        ));
    }

    #[tokio::test]
    async fn executor_dispatcher_dispatches_multiple_selectors_and_handlers() {
        // ARRANGE
        let mut executor = Dispatcher::new(
            "executor",
            [
                Registration::new(FIRST_SECOND, TestExecutor { id: "first" }),
                Registration::new(THIRD_ONLY, TestExecutor { id: "second" }),
            ],
        );
        let first = selector_resource(FIRST, "first0");
        let second = selector_resource(SECOND, "second0");
        let third = selector_resource(THIRD, "third0");
        let mut unknown_value = first.value().clone();
        unknown_value["api_version"] = json!("test.example/v9");
        let unknown = Resource::parse(unknown_value).unwrap();

        // ACT
        let first_update = executor.converge(&first).await.unwrap().unwrap();
        let second_update = executor.converge(&second).await.unwrap().unwrap();
        let third_update = executor.converge(&third).await.unwrap().unwrap();
        let unknown_error = executor.converge(&unknown).await.unwrap_err();

        // ASSERT
        assert_eq!(first_update.status, json!({ "handler": "first" }));
        assert_eq!(second_update.status, json!({ "handler": "first" }));
        assert_eq!(third_update.status, json!({ "handler": "second" }));
        assert!(matches!(
            unknown_error,
            RuntimeError::Other(message)
                if message == "no executor handler registered for test.example/v9/First"
        ));
    }

    #[test]
    fn production_controller_rejects_unknown_and_mismatched_selectors() {
        // ARRANGE
        let mut controller = controller();
        let link = link_resource();
        let mut unknown_value = link.value().clone();
        unknown_value["kind"] = json!("GlobalDns");
        let unknown = Resource::parse(unknown_value).unwrap();
        let mut mismatched_value = link.value().clone();
        mismatched_value["api_version"] = json!("network.muak.dev/v2");
        let mismatched = Resource::parse(mismatched_value).unwrap();

        // ACT
        let link_route = controller.route_mut(&link).is_ok();
        let unknown_error = controller.route_mut(&unknown).err().unwrap();
        let mismatch_error = controller.route_mut(&mismatched).err().unwrap();

        // ASSERT
        assert!(link_route);
        assert!(matches!(
            unknown_error,
            RuntimeError::Other(message)
                if message == "no controller handler registered for network.muak.dev/v1alpha1/GlobalDns"
        ));
        assert!(matches!(
            mismatch_error,
            RuntimeError::Other(message)
                if message == "no controller handler registered for network.muak.dev/v2/Link"
        ));
    }

    #[test]
    fn binaries_and_settings_do_not_hardcode_link_selectors() {
        // ARRANGE
        let sources = [
            include_str!("bin/network-controller.rs"),
            include_str!("bin/network-executor.rs"),
            include_str!("app/settings.rs"),
        ];
        let forbidden = ["network.muak.dev", "LINK_API_VERSION", "LINK_KIND"];

        // ACT
        let findings = sources
            .iter()
            .flat_map(|source| forbidden.iter().map(move |needle| source.contains(needle)))
            .filter(|found| *found)
            .count();

        // ASSERT
        assert_eq!(findings, 0);
    }
}
