//! Release-level settings (registry and catalog version).

use serde::{Deserialize, Serialize};

/// Release-level configuration for the Muak system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Registry serving the catalog (e.g. `ghcr.io/muak-os`).
    pub registry: String,
    /// Deployed catalog release (e.g. `v1.1.0`).
    pub version: String,
}
