//! Layer 3 ownership of the interface that carries the uplink.

use netmodel::Name;

use crate::{Supervisor, provision};

/// Returns the interface that owns layer 3.
pub(crate) fn owner(supervisor: &Supervisor) -> Option<&Name> {
    if let Some(owner) = supervisor.state.l3_owner.as_ref()
        && supervisor.topology.known.contains(owner)
    {
        return Some(owner);
    }

    let uplink = supervisor.state.uplink.as_ref()?;
    if !supervisor.topology.known.contains(uplink) {
        return None;
    }

    let owner = supervisor.topology.owners.get(uplink).unwrap_or(uplink);

    if supervisor.topology.known.contains(owner) {
        Some(owner)
    } else {
        Some(uplink)
    }
}

/// Returns true when `name` is the target of a configured interface.
pub(crate) fn is_configured_target(supervisor: &Supervisor, name: &Name) -> bool {
    supervisor.config.interfaces.iter().any(|config| {
        provision::has_config(config)
            && supervisor
                .resolve_name(config.name)
                .is_some_and(|resolved| &provision::resolve_owner(supervisor, &resolved) == name)
    })
}

/// Returns true when `name` is attached to a bridge that owns its layer 3.
pub(crate) fn is_enslaved(supervisor: &Supervisor, name: &Name) -> bool {
    supervisor
        .topology
        .owners
        .get(name)
        .is_some_and(|owner| owner != name)
        || supervisor.topology.enslaved.contains_key(name)
}
