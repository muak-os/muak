//! Shared link fixtures for netmodel integration tests.

#![cfg(test)]

use mac::Mac;
use netmodel::{AdminState, CarrierState, Link, LinkId, LinkKind, LinkState, Name};

/// Builds a link with the given name and state.
#[must_use = "the test needs the link to select against"]
pub(crate) fn link(name: &str, state: LinkState) -> Link {
    link_with_id(name, LinkId::new(0), state)
}

/// Builds a link with the given name, identifier and state.
#[must_use = "the test needs the link to select against"]
pub(crate) fn link_with_id(name: &str, id: LinkId, state: LinkState) -> Link {
    link_with_parts(name, id, state.admin(), state.carrier())
}

/// Builds a link with explicit administrative and carrier parts.
#[must_use = "the test needs the link to select against"]
pub(crate) fn link_with_parts(
    name: &str,
    id: LinkId,
    admin: AdminState,
    carrier: CarrierState,
) -> Link {
    Link {
        name: Name::new(name).expect("valid name"),
        id,
        mac: Mac::default(),
        mtu: 1500,
        admin,
        carrier,
        kind: LinkKind::Other,
        master: None,
        bond: None,
    }
}
