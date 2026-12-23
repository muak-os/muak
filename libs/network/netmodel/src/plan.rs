//! Parameters of links the runtime must ensure exist.

#[cfg(feature = "alloc")]
use crate::BridgeConfig;
use crate::{Name, VlanConfig, VlanId, bond};

/// Parameters of a link the runtime must ensure exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkSpec {
    /// A virtual link with no physical backing.
    Dummy,
    /// A bridge device.
    Bridge {
        /// Whether Spanning Tree Protocol is enabled.
        stp: bool,
    },
    /// An 802.1Q VLAN stacked on another link.
    Vlan {
        /// Name of the link the VLAN is stacked on.
        parent: Name,
        /// VLAN identifier carried by the link.
        id: VlanId,
    },
    /// An aggregated link made of several physical ports.
    Bond {
        /// Parameters of the aggregated link.
        options: bond::Options,
    },
}

#[cfg(feature = "alloc")]
impl From<&BridgeConfig> for LinkSpec {
    fn from(config: &BridgeConfig) -> Self {
        Self::Bridge { stp: config.stp }
    }
}

impl From<&VlanConfig> for LinkSpec {
    fn from(config: &VlanConfig) -> Self {
        Self::Vlan {
            parent: config.parent,
            id: config.id,
        }
    }
}
