//! Owned actions queued by the policy and rendered into borrowed effects.

use netmodel::Name;

/// One queued supervisor action.
#[derive(Debug)]
pub(crate) enum Action {
    /// Discover the current links.
    Discover,
    /// Probe carrier state after re-reading the link state.
    ProbeCarriers,
    /// Bring one administratively down link up.
    SetLinkUp {
        /// Link to activate.
        name: Name,
    },
    /// Ensure the link exists with the given specification.
    EnsureLink {
        /// Link name.
        name: Name,
        /// Link specification to apply.
        spec: netmodel::LinkSpec,
    },
    /// Enslave a port to a bridge.
    Enslave {
        /// Port to enslave.
        port: Name,
        /// Bridge the port joins.
        master: Name,
    },
    /// Detach a port from its bridge.
    Detach {
        /// Port to detach.
        port: Name,
    },
    /// Configure the interface at `index` through `target`.
    Configure {
        /// Index of the interface configuration.
        #[cfg(any(feature = "ipv4", feature = "ipv6"))]
        index: usize,
        /// Interface that owns layer 3.
        target: Name,
    },
    /// Ask an active interface to reconcile its methods.
    ReconcileInterface {
        /// Interface to reconcile.
        name: Name,
    },
    /// Shut an interface down.
    ShutdownInterface {
        /// Interface to shut down.
        name: Name,
    },
    /// Publish the supervisor status.
    Publish,
    /// Write the resolver configuration.
    WriteResolver,
}
