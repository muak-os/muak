//! Static controller definitions and their runtime configuration.

use core::time::Duration;

use reconcile_core::key::Kind;

/// Static definition of one controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControllerDefinition {
    /// Stable controller name.
    pub name: &'static str,
    /// API group the controller owns.
    pub group: &'static str,
    /// Kinds the controller reads.
    pub inputs: &'static [Kind],
    /// Kinds the controller writes.
    pub outputs: &'static [Kind],
    /// Kinds owned by the controller.
    pub owns: &'static [Kind],
    /// How many reconciles may run at once.
    pub concurrency: Concurrency,
    /// Rate limiter settings for retries.
    pub rate_limiter: RateLimiterConfig,
    /// Maximum time to wait for the initial sync before reconciling.
    pub sync_timeout: Duration,
}

/// Allowed reconcile concurrency for one controller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Concurrency {
    /// One reconcile at a time.
    #[default]
    Serial,
    /// Up to the given number of reconciles at a time.
    ///
    /// `0` is invalid and treated as `Serial`.
    Parallel(u16),
}

/// Rate limiter settings applied to transient retries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimiterConfig {
    /// Base delay between retries.
    pub base: Duration,
    /// Maximum delay between retries.
    pub cap: Duration,
    /// Maximum number of retries before giving up.
    pub max_retries: u32,
}

impl Default for RateLimiterConfig {
    fn default() -> Self {
        Self {
            base: Duration::from_millis(5),
            cap: Duration::from_secs(1000),
            max_retries: 15,
        }
    }
}
