//! System state collection from /proc, /sys and the booted medium.

mod netinfo;
mod proc;

use std::time::SystemTime;

use netinfo::read_interfaces;
use proc::{
    read_cpu, read_dns, read_host_name, read_memory, read_ntp_server, read_secure_boot,
    read_system_status, read_uptime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemStatus {
    Installed,
    Maintenance,
}

/// Snapshot of system state at a point in time.
#[derive(Debug, Clone)]
pub(crate) struct SystemState {
    pub hostname: String,
    pub version: String,
    pub uptime: Uptime,
    pub cpu: CpuUsage,
    pub memory: MemoryInfo,
    pub system_status: SystemStatus,
    pub secure_boot: secureboot::Status,
    pub secure_boot_mismatch: Option<secureboot::Mismatch>,
    pub ntp_server: Option<String>,
    pub interfaces: Vec<NetInterface>,
    pub gateway: Option<String>,
    pub dns_servers: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Uptime {
    pub days: u64,
    pub hours: u64,
    pub minutes: u64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CpuUsage {
    pub permille: u64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MemoryInfo {
    pub total_kb: u64,
    pub used_kb: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct NetInterface {
    pub name: String,
    pub addresses: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct CpuTicks {
    idle: u64,
    total: u64,
}

/// Holds previous poll data and reusable read buffers so periodic collection
/// allocates nothing beyond the returned snapshot.
#[derive(Debug, Default)]
pub(crate) struct PollState {
    prev_cpu: CpuTicks,
    scratch: String,
    net_scratch: String,
    config_stamp: Option<SystemTime>,
    config: Option<config::system::Config>,
    version_cache: Option<String>,
}

impl MemoryInfo {
    pub(crate) const fn permille(&self) -> u64 {
        if self.total_kb == 0 {
            return 0;
        }
        self.used_kb.saturating_mul(1000).div_euclid(self.total_kb)
    }
}

/// Collects a full system state snapshot.
pub(crate) fn collect(poll: &mut PollState) -> SystemState {
    let hostname = read_host_name(poll);
    let uptime = read_uptime(&mut poll.scratch);
    let cpu = read_cpu(&mut poll.scratch, &mut poll.prev_cpu);
    let memory = read_memory(&mut poll.scratch);
    let ntp_server = read_ntp_server(poll);
    let interfaces = read_interfaces(&mut poll.scratch, &mut poll.net_scratch);
    let gateway = netinfo::read_gateway(&mut poll.scratch);
    let dns_servers = read_dns(&mut poll.scratch);
    let (secure_boot, secure_boot_mismatch) = read_secure_boot(poll);
    let version = read_version(poll);

    SystemState {
        hostname,
        version,
        uptime,
        cpu,
        memory,
        system_status: read_system_status(),
        secure_boot,
        secure_boot_mismatch,
        ntp_server,
        interfaces,
        gateway,
        dns_servers,
    }
}

fn read_version(poll: &mut PollState) -> String {
    if let Some(version) = poll.version_cache.as_ref() {
        return version.clone();
    }

    let version = medium::version().unwrap_or_default();
    poll.version_cache = Some(version.clone());

    version
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_info_percent_zero_total() {
        // ARRANGE
        let memory = MemoryInfo {
            total_kb: 0,
            used_kb: 0,
        };

        // ACT / ASSERT
        assert_eq!(memory.permille(), 0);
    }

    #[test]
    fn memory_info_percent_half() {
        // ARRANGE
        let memory = MemoryInfo {
            total_kb: 1000,
            used_kb: 500,
        };

        // ACT / ASSERT
        assert_eq!(memory.permille(), 500);
    }

    #[test]
    fn uptime_default_is_zeroed() {
        // ACT
        let uptime = Uptime::default();

        // ASSERT
        assert_eq!((uptime.days, uptime.hours, uptime.minutes), (0, 0, 0));
    }

    #[test]
    fn cpu_ticks_default_is_zeroed() {
        // ACT
        let ticks = CpuTicks::default();

        // ASSERT
        assert_eq!((ticks.idle, ticks.total), (0, 0));
    }

    #[test]
    fn poll_state_default_is_empty() {
        // ACT
        let poll = PollState::default();

        // ASSERT
        assert_eq!(poll.prev_cpu.idle, 0);
        assert_eq!(poll.scratch, "");
        assert_eq!(poll.net_scratch, "");
        assert!(poll.config_stamp.is_none());
        assert!(poll.config.is_none());
        assert!(poll.version_cache.is_none());
    }
}
