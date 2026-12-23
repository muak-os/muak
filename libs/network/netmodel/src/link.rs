//! Link snapshots and addressing.

use core::net::IpAddr;

use mac::Mac;

use crate::{AdminState, CarrierState, LinkId, LinkKind, LinkState, Name, bond};

/// A domain snapshot of a network link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Interface label.
    pub name: Name,
    /// Opaque backend link identifier.
    pub id: LinkId,
    /// Hardware address.
    pub mac: Mac,
    /// Maximum transmission unit in bytes.
    pub mtu: u32,
    /// Administrative state.
    pub admin: AdminState,
    /// Carrier state.
    pub carrier: CarrierState,
    /// Backend-reported kind of the link.
    pub kind: LinkKind,
    /// Identifier of the master (bridge/bond) this device is enslaved to, if any.
    pub master: Option<LinkId>,
    /// Bond state the backend reports for this link, when the link is a bond.
    pub bond: Option<bond::State>,
}

/// An IP address with its prefix length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address {
    /// Assigned IP address.
    pub address: IpAddr,
    /// Prefix length in bits.
    pub prefix_len: u8,
}

/// A route destination with an optional gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    /// Destination IP address.
    pub destination: IpAddr,
    /// Prefix length in bits.
    pub prefix_len: u8,
    /// Optional gateway for the route.
    pub gateway: Option<IpAddr>,
}

impl Link {
    /// Returns the combined administrative and carrier state.
    #[must_use = "every readiness decision is derived from the link state"]
    pub const fn state(&self) -> LinkState {
        LinkState::from_parts(self.admin, self.carrier)
    }

    /// Returns true when the link is administratively up.
    #[must_use = "callers must skip administratively disabled links"]
    pub const fn is_admin_up(&self) -> bool {
        self.admin.is_up()
    }

    /// Returns true when the underlying link has an active carrier signal.
    #[must_use = "callers must skip links without a carrier"]
    pub const fn has_carrier(&self) -> bool {
        self.state().has_carrier()
    }
}
