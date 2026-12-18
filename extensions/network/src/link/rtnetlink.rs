//! Real Link backend over rtnetlink through the workspace tokio network runtime.

use core::future::Future;

use net_runtime_tokio::Tokio;
use netmodel::{LinkKind, Name};

use crate::link::ports::{BackendError, LinkBackend, LinkObservation};

/// Classification of the interface currently occupying a desired dummy name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExistingLink {
    /// No interface uses the name.
    Missing,
    /// A dummy interface uses the name and is managed by the Link resource.
    Dummy,
    /// A non-dummy interface uses the name and must never be mutated or deleted.
    Foreign,
}

/// Link backend backed by the Linux rtnetlink API.
pub struct NetlinkBackend {
    runtime: Tokio,
}

impl NetlinkBackend {
    /// Opens the rtnetlink connection on the current multi-threaded tokio runtime.
    ///
    /// # Errors
    ///
    /// Returns [`BackendError`] when no tokio runtime is active, the active runtime is
    /// current-thread, or the netlink socket cannot be opened.
    pub fn new() -> Result<Self, BackendError> {
        multi_thread_handle()?;
        let runtime = Tokio::new().map_err(|error| BackendError::new(error.to_string()))?;

        Ok(Self { runtime })
    }
}

impl LinkBackend for NetlinkBackend {
    fn observe(&mut self, name: &str) -> Result<LinkObservation, BackendError> {
        let name = interface_name(name)?;
        let runtime = &self.runtime;
        let link = block_on(net_runtime::Link::link(runtime, &name))?;

        let observation = match (classify(link.as_ref().map(|found| found.kind)), link) {
            (ExistingLink::Dummy, Some(link)) => LinkObservation {
                exists: true,
                admin: link.is_admin_up(),
                mtu: Some(link.mtu),
            },
            _ => LinkObservation {
                exists: false,
                admin: false,
                mtu: None,
            },
        };

        Ok(observation)
    }

    fn ensure_dummy(&mut self, name: &str) -> Result<(), BackendError> {
        let name = interface_name(name)?;
        let runtime = &self.runtime;
        let link = block_on(net_runtime::Link::link(runtime, &name))?;

        match classify(link.as_ref().map(|found| found.kind)) {
            ExistingLink::Missing => block_on(net_runtime::Link::ensure_link(
                runtime,
                &name,
                netmodel::LinkSpec::Dummy,
            )),
            ExistingLink::Dummy => Ok(()),
            ExistingLink::Foreign => Err(foreign_interface(&name)),
        }
    }

    fn delete(&mut self, name: &str) -> Result<(), BackendError> {
        let name = interface_name(name)?;
        let runtime = &self.runtime;
        let link = block_on(net_runtime::Link::link(runtime, &name))?;

        match classify(link.as_ref().map(|found| found.kind)) {
            ExistingLink::Dummy => block_on(net_runtime::Link::delete(runtime, &name)),
            ExistingLink::Missing | ExistingLink::Foreign => Ok(()),
        }
    }

    fn set_up(&mut self, name: &str, up: bool) -> Result<(), BackendError> {
        let name = interface_name(name)?;
        let runtime = &self.runtime;
        let link = block_on(net_runtime::Link::link(runtime, &name))?;

        match classify(link.as_ref().map(|found| found.kind)) {
            ExistingLink::Dummy => apply_admin(runtime, &name, up),
            ExistingLink::Missing => Err(missing_interface(&name)),
            ExistingLink::Foreign => Err(foreign_interface(&name)),
        }
    }

    fn set_mtu(&mut self, name: &str, mtu: u32) -> Result<(), BackendError> {
        let name = interface_name(name)?;
        let runtime = &self.runtime;
        let link = block_on(net_runtime::Link::link(runtime, &name))?;

        match classify(link.as_ref().map(|found| found.kind)) {
            ExistingLink::Dummy => block_on(net_runtime::Link::set_mtu(runtime, &name, mtu)),
            ExistingLink::Missing => Err(missing_interface(&name)),
            ExistingLink::Foreign => Err(foreign_interface(&name)),
        }
    }
}

const fn classify(kind: Option<LinkKind>) -> ExistingLink {
    match kind {
        None => ExistingLink::Missing,
        Some(LinkKind::Dummy) => ExistingLink::Dummy,
        Some(_) => ExistingLink::Foreign,
    }
}

fn apply_admin(runtime: &Tokio, name: &Name, up: bool) -> Result<(), BackendError> {
    if up {
        block_on(net_runtime::Link::set_up(runtime, name))
    } else {
        block_on(net_runtime::Link::set_down(runtime, name))
    }
}

fn interface_name(name: &str) -> Result<Name, BackendError> {
    Name::new(name).map_err(|error| BackendError::new(error.to_string()))
}

fn foreign_interface(name: &Name) -> BackendError {
    BackendError::new(format!(
        "interface {name} already exists and is not a dummy link"
    ))
}

fn missing_interface(name: &Name) -> BackendError {
    BackendError::new(format!("interface {name} does not exist"))
}

fn multi_thread_handle() -> Result<tokio::runtime::Handle, BackendError> {
    let handle = tokio::runtime::Handle::try_current().map_err(|error| {
        BackendError::new(format!(
            "netlink backend requires a multi-threaded tokio runtime: {error}"
        ))
    })?;
    if handle.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        return Err(BackendError::new(
            "netlink backend requires a multi-threaded tokio runtime; current-thread runtime is unsupported",
        ));
    }

    Ok(handle)
}

fn block_on<F, T>(future: F) -> Result<T, BackendError>
where
    F: Future<Output = net_runtime::error::Result<T>>,
{
    let handle = multi_thread_handle()?;

    tokio::task::block_in_place(|| handle.block_on(future))
        .map_err(|error| BackendError::new(error.to_string()))
}

#[cfg(test)]
mod tests {
    use netmodel::LinkKind;

    use super::{ExistingLink, NetlinkBackend, classify, multi_thread_handle};

    #[test]
    fn classifies_missing_dummy_and_foreign_links() {
        // ARRANGE
        let cases = [
            None,
            Some(LinkKind::Dummy),
            Some(LinkKind::Ethernet),
            Some(LinkKind::Loopback),
            Some(LinkKind::Bridge),
            Some(LinkKind::Virtual),
            Some(LinkKind::Other),
        ];
        let expected = [
            ExistingLink::Missing,
            ExistingLink::Dummy,
            ExistingLink::Foreign,
            ExistingLink::Foreign,
            ExistingLink::Foreign,
            ExistingLink::Foreign,
            ExistingLink::Foreign,
        ];

        // ACT
        let results = cases.map(classify);

        // ASSERT
        assert_eq!(results, expected);
    }

    #[test]
    fn new_rejects_missing_runtime() {
        // ARRANGE
        // No tokio runtime is active on this test thread.

        // ACT
        let result = NetlinkBackend::new();

        // ASSERT
        let error = result.err().expect("missing runtime must be rejected");
        assert!(error.detail().contains("multi-threaded tokio runtime"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn new_rejects_current_thread_runtime_without_panicking() {
        // ARRANGE
        // A current-thread tokio runtime is active on this test thread.

        // ACT
        let result = NetlinkBackend::new();

        // ASSERT
        let error = result
            .err()
            .expect("current-thread runtime must be rejected");
        assert!(
            error
                .detail()
                .contains("current-thread runtime is unsupported")
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn new_accepts_multi_thread_runtime() {
        // ARRANGE
        // A multi-thread tokio runtime is active on this test thread.

        // ACT
        let result = NetlinkBackend::new();

        // ASSERT
        result.expect("multi-thread runtime must be accepted");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn multi_thread_handle_accepts_multi_thread_runtime() {
        // ARRANGE
        // A multi-thread tokio runtime is active on this test thread.

        // ACT
        let result = multi_thread_handle();

        // ASSERT
        result.expect("multi-thread runtime must be accepted");
    }
}
