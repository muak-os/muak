//! RFC 4862 SLAAC and RFC 4861 router discovery finite state machine.

#![warn(missing_docs)]

extern crate alloc;

mod address;
mod method;

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::net::Ipv6Addr;
use core::time::Duration;
use std::time::Instant;

use ip_method::LinkInfo;

use crate::method::Action;
use crate::method::state::{ManagedAddress, ManagedDns, ManagedRouter};

const SOLICITATION_LEN: usize = 8;
const MAX_RTR_SOLICITATIONS: u32 = 3;
const RTR_SOLICITATION_INTERVAL: Duration = Duration::from_secs(4);

/// Maximum number of addresses a view holds; the method autoconfigures one address.
pub const MAX_ADDRESSES: usize = 1;
/// Maximum number of routers a view holds; the method tracks one default router.
pub const MAX_ROUTERS: usize = 1;
/// Maximum number of DNS servers a view holds; advertised servers and configured
/// fallback entries beyond it are ignored.
pub const MAX_DNS: usize = 4;

/// Addresses, routers, and DNS servers derived from router advertisements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    // Populated slots come first; the remaining slots stay `None`.
    addresses: [Option<(Ipv6Addr, u8)>; MAX_ADDRESSES],
    routers: [Option<Ipv6Addr>; MAX_ROUTERS],
    dns: [Option<Ipv6Addr>; MAX_DNS],
}

impl View {
    /// Iterates the configured address and prefix length pairs in order.
    #[must_use = "callers report the configured addresses"]
    pub fn addresses(&self) -> impl Iterator<Item = (Ipv6Addr, u8)> + '_ {
        self.addresses.iter().flatten().copied()
    }

    /// Iterates the known router addresses in order.
    #[must_use = "callers report the known routers"]
    pub fn routers(&self) -> impl Iterator<Item = Ipv6Addr> + '_ {
        self.routers.iter().flatten().copied()
    }

    /// Iterates the learned DNS servers in order.
    #[must_use = "callers report the learned DNS servers"]
    pub fn dns(&self) -> impl Iterator<Item = Ipv6Addr> + '_ {
        self.dns.iter().flatten().copied()
    }
}

/// RFC 4862 stateless address autoconfiguration method.
pub struct Slaac {
    link: LinkInfo,
    fallback_dns: Vec<Ipv6Addr>,
    open: bool,
    running: bool,
    solicited: bool,
    solicitation_attempt: u32,
    solicitation_at: Option<Instant>,
    retry_at: Option<Instant>,
    address: Option<ManagedAddress>,
    router: Option<ManagedRouter>,
    dns_servers: Vec<ManagedDns>,
    queue: VecDeque<Action>,
    solicitation: [u8; SOLICITATION_LEN],
}
