//! Lease timing and construction from an ACK.

use core::net::Ipv4Addr;
use core::time::Duration;
use std::time::SystemTime;

use dhcp_proto::ParsedOptions;

use crate::{Lease, MAX_DNS};

const DEFAULT_SECS: u32 = 3600;
const DEFAULT_PREFIX_LEN: u8 = 24;

impl Lease {
    /// Returns the absolute expiry time of this lease.
    #[must_use = "callers must renew the lease before it expires"]
    pub fn expiry(&self) -> SystemTime {
        self.obtained_at
            .checked_add(self.lease_time)
            .unwrap_or(self.obtained_at)
    }

    /// Iterates the DNS servers advertised by the server in order.
    #[must_use = "callers report the advertised DNS servers"]
    pub fn dns(&self) -> impl Iterator<Item = Ipv4Addr> + '_ {
        self.dns_servers.iter().flatten().copied()
    }

    pub(super) fn from_ack(
        obtained_at: SystemTime,
        assigned_ip: Ipv4Addr,
        server_ip: Ipv4Addr,
        options: ParsedOptions<'_>,
    ) -> Self {
        let lease_seconds = options.lease_time.unwrap_or(DEFAULT_SECS);
        let prefix_len = options.subnet_mask.map_or(DEFAULT_PREFIX_LEN, |mask| {
            let ones = mask.octets().into_iter().map(u8::count_ones).sum::<u32>();
            u8::try_from(ones).unwrap_or(DEFAULT_PREFIX_LEN)
        });
        let renewal = lease_seconds.saturating_div(2);
        let rebind = lease_seconds.saturating_mul(7).saturating_div(8);
        let server_ip = options.server_id.unwrap_or(server_ip);
        let mut dns_servers = [None; MAX_DNS];
        for (slot, server) in dns_servers.iter_mut().zip(options.dns_servers) {
            *slot = Some(server);
        }

        Self {
            obtained_at,
            lease_time: Duration::from_secs(u64::from(lease_seconds)),
            renewal_time: Duration::from_secs(u64::from(renewal)),
            rebind_time: Duration::from_secs(u64::from(rebind)),
            server_ip,
            assigned_ip,
            prefix_len,
            gateway: options.router,
            dns_servers,
        }
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::time::SystemTime;

    use dhcp_proto::{message_type, options};

    use super::*;

    const SERVER_DNS: Ipv4Addr = Ipv4Addr::new(8, 8, 8, 8);

    fn dns_of(servers: &[Ipv4Addr]) -> [Option<Ipv4Addr>; MAX_DNS] {
        let mut dns = [None; MAX_DNS];
        for (slot, &server) in dns.iter_mut().zip(servers) {
            *slot = Some(server);
        }

        dns
    }

    fn make_lease(obtained_at: SystemTime, lease_secs: u64) -> Lease {
        Lease {
            obtained_at,
            lease_time: Duration::from_secs(lease_secs),
            renewal_time: Duration::from_secs(lease_secs.saturating_div(2)),
            rebind_time: Duration::from_secs(lease_secs.saturating_mul(7).saturating_div(8)),
            server_ip: Ipv4Addr::new(192, 168, 1, 1),
            assigned_ip: Ipv4Addr::new(192, 168, 1, 100),
            prefix_len: 24,
            gateway: Some(Ipv4Addr::new(192, 168, 1, 1)),
            dns_servers: dns_of(&[SERVER_DNS]),
        }
    }

    #[test]
    fn expiry_is_obtained_plus_lease_time() {
        // ARRANGE
        let obtained = SystemTime::UNIX_EPOCH
            .checked_add(Duration::from_secs(1000))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let lease = make_lease(obtained, 3600);
        let expected = obtained
            .checked_add(Duration::from_hours(1))
            .unwrap_or(obtained);

        // ACT
        let result = lease.expiry();

        // ASSERT
        assert_eq!(result, expected);
    }

    #[test]
    fn expiry_at_epoch() {
        // ARRANGE
        let lease = make_lease(SystemTime::UNIX_EPOCH, 86400);
        let expected = SystemTime::UNIX_EPOCH
            .checked_add(Duration::from_hours(24))
            .unwrap_or(SystemTime::UNIX_EPOCH);

        // ACT
        let result = lease.expiry();

        // ASSERT
        assert_eq!(result, expected);
    }

    #[test]
    fn from_ack_defaults() {
        // ARRANGE
        let mut options = options::parse(&[]);
        options.message_type = Some(message_type::ACK);
        options.server_id = Some(Ipv4Addr::new(192, 168, 1, 1));

        // ACT
        let lease = Lease::from_ack(
            SystemTime::UNIX_EPOCH,
            Ipv4Addr::new(10, 0, 0, 1),
            Ipv4Addr::new(192, 168, 1, 1),
            options,
        );

        // ASSERT
        assert_eq!(lease.assigned_ip, Ipv4Addr::new(10, 0, 0, 1));
        assert_eq!(lease.server_ip, Ipv4Addr::new(192, 168, 1, 1));
        assert_eq!(lease.prefix_len, DEFAULT_PREFIX_LEN);
        assert_eq!(
            lease.lease_time,
            Duration::from_secs(u64::from(DEFAULT_SECS))
        );
        assert!(lease.gateway.is_none());
        assert!(lease.dns().next().is_none());
    }

    #[test]
    fn from_ack_adopts_server_identifier() {
        // ARRANGE
        let started_with = Ipv4Addr::new(192, 168, 1, 1);
        let answered_by = Ipv4Addr::new(192, 168, 1, 254);
        let mut options = options::parse(&[]);
        options.message_type = Some(message_type::ACK);
        options.server_id = Some(answered_by);

        // ACT
        let lease = Lease::from_ack(
            SystemTime::UNIX_EPOCH,
            Ipv4Addr::new(10, 0, 0, 1),
            started_with,
            options,
        );

        // ASSERT
        assert_eq!(lease.server_ip, answered_by);
    }

    #[test]
    fn from_ack_keeps_server_without_identifier() {
        // ARRANGE
        let started_with = Ipv4Addr::new(192, 168, 1, 1);
        let mut options = options::parse(&[]);
        options.message_type = Some(message_type::ACK);

        // ACT
        let lease = Lease::from_ack(
            SystemTime::UNIX_EPOCH,
            Ipv4Addr::new(10, 0, 0, 1),
            started_with,
            options,
        );

        // ASSERT
        assert_eq!(lease.server_ip, started_with);
    }

    #[test]
    fn from_ack_with_all_options() {
        // ARRANGE
        let dns = [6, 4, 8, 8, 8, 8];
        let mut options = options::parse(&dns);
        options.message_type = Some(message_type::ACK);
        options.server_id = Some(Ipv4Addr::new(192, 168, 1, 1));
        options.subnet_mask = Some(Ipv4Addr::new(255, 255, 255, 0));
        options.router = Some(Ipv4Addr::new(192, 168, 1, 1));
        options.lease_time = Some(7200);

        // ACT
        let lease = Lease::from_ack(
            SystemTime::UNIX_EPOCH,
            Ipv4Addr::new(10, 0, 0, 1),
            Ipv4Addr::new(192, 168, 1, 1),
            options,
        );

        // ASSERT
        assert_eq!(lease.prefix_len, 24);
        assert_eq!(lease.gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(lease.dns().eq([SERVER_DNS]));
        assert_eq!(lease.lease_time, Duration::from_hours(2));
        assert_eq!(lease.renewal_time, Duration::from_hours(1));
        assert_eq!(lease.rebind_time, Duration::from_mins(105));
    }

    #[test]
    fn from_ack_keeps_dns_within_capacity() {
        // ARRANGE
        let mut options = options::parse(&[
            6, 20, 10, 0, 0, 1, 10, 0, 0, 2, 10, 0, 0, 3, 10, 0, 0, 4, 10, 0, 0, 5,
        ]);
        options.message_type = Some(message_type::ACK);

        // ACT
        let lease = Lease::from_ack(
            SystemTime::UNIX_EPOCH,
            Ipv4Addr::new(10, 0, 0, 1),
            Ipv4Addr::new(192, 168, 1, 1),
            options,
        );

        // ASSERT
        assert!(lease.dns().eq([
            Ipv4Addr::new(10, 0, 0, 1),
            Ipv4Addr::new(10, 0, 0, 2),
            Ipv4Addr::new(10, 0, 0, 3),
            Ipv4Addr::new(10, 0, 0, 4),
        ]));
    }
}
