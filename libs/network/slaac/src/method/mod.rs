//! Sans-io SLAAC step, input dispatch, and effect pumping.

mod intent;
mod ra;
mod solicit;
pub(crate) mod state;
mod step;
mod timers;

use alloc::collections::VecDeque;
use std::time::{Instant, SystemTime};

use ip_method::{Event, Input, LinkInfo, Method, Step};
use netmodel::Ipv6Config;

use crate::{MAX_ADDRESSES, MAX_DNS, MAX_ROUTERS, SOLICITATION_LEN, Slaac, View};

/// One queued step action that becomes an effect when pumped.
pub(crate) enum Action {
    Open,
    Close,
    SendSolicitation,
    Emit(Event),
}

impl Method for Slaac {
    type View = View;

    fn step(&mut self, now: Instant, _wall: SystemTime, input: Input<'_>) -> Step<'_> {
        step::apply(self, now, input);
        step::tick(self, now);

        step::pump(self, now)
    }

    fn next_wake(&self, now: Instant) -> Option<Instant> {
        timers::next_wake(self, now)
    }

    fn view(&self) -> Option<Self::View> {
        report(self)
    }
}

impl Slaac {
    /// Creates a SLAAC method for the given link and IPv6 configuration.
    #[must_use = "the method owns the provisioning state"]
    pub fn new(link: LinkInfo, config: Ipv6Config) -> Self {
        let mut fallback_dns = config.dns;
        fallback_dns.truncate(MAX_DNS);

        Self {
            fallback_dns,
            link,
            open: false,
            running: false,
            solicited: false,
            solicitation_attempt: 0,
            solicitation_at: None,
            retry_at: None,
            address: None,
            router: None,
            dns_servers: Vec::new(),
            queue: VecDeque::new(),
            solicitation: [0_u8; SOLICITATION_LEN],
        }
    }

    pub(crate) fn warn(&mut self, message: String) {
        self.queue.push_back(Action::Emit(Event::Warning(message)));
    }
}

fn report(method: &Slaac) -> Option<View> {
    if method.address.is_none() && method.router.is_none() && method.dns_servers.is_empty() {
        return None;
    }

    let mut addresses = [None; MAX_ADDRESSES];
    for (slot, address) in addresses.iter_mut().zip(method.address.iter()) {
        *slot = Some((address.address, address.prefix_len));
    }
    let mut routers = [None; MAX_ROUTERS];
    for (slot, router) in routers.iter_mut().zip(method.router.iter()) {
        *slot = Some(router.value);
    }
    let mut dns = [None; MAX_DNS];
    for (slot, server) in dns.iter_mut().zip(&method.dns_servers) {
        *slot = Some(server.value);
    }

    Some(View {
        addresses,
        routers,
        dns,
    })
}
