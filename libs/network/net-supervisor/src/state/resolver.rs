//! Nameservers the supervisor last asked the runtime to write.

use core::net::{Ipv4Addr, Ipv6Addr};

/// Desired nameservers per address family.
#[derive(Debug, Default)]
pub(crate) struct Resolver {
    pub(crate) v4: Vec<Ipv4Addr>,
    pub(crate) v6: Vec<Ipv6Addr>,
}

impl Resolver {
    /// Forgets every desired nameserver.
    pub(crate) fn reset(&mut self) {
        self.v4.clear();
        self.v6.clear();
    }
}
