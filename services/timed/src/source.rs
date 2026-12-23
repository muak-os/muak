//! Time source selection.

use core::time::Duration;

use anyhow::Result;
use config::system::host::Clock;

use crate::{hypervisor, ntp};

/// Performs a single synchronization attempt against the selected clock source.
pub(crate) async fn sync(clock: Clock, server: &str) -> Result<(Clock, Duration)> {
    match clock {
        Clock::Hypervisor => hypervisor::sync().map(|offset| (Clock::Hypervisor, offset)),
        Clock::Ntp => ntp::sync(server).await.map(|offset| (Clock::Ntp, offset)),
        Clock::Auto => match hypervisor::sync() {
            Ok(offset) => Ok((Clock::Hypervisor, offset)),
            Err(ptp_error) => ntp::sync(server)
                .await
                .map(|offset| (Clock::Ntp, offset))
                .map_err(|ntp_error| {
                    anyhow::anyhow!(
                        "hypervisor clock unavailable: {ptp_error:#}; NTP sync failed: {ntp_error:#}"
                    )
                }),
        },
    }
}
