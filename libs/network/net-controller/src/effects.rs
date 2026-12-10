//! Effects the link machine requests and their journal summaries.

use reconcile_core::key::Name;
use reconcile_runtime::effects::{AnyEffect, EffectSummary};

/// Identity of a [`LinkEffect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectId {
    /// Deletes the dummy link.
    Delete,
    /// Ensures the dummy link exists.
    EnsureDummy,
    /// Brings the link down.
    SetDown,
    /// Applies the MTU.
    SetMtu,
    /// Brings the link up.
    SetUp,
}

/// Change the link machine asks the executor to apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkEffect {
    /// Deletes the dummy link called `name`.
    Delete {
        /// Interface name.
        name: Name,
    },
    /// Ensures a dummy link called `name` exists.
    EnsureDummy {
        /// Interface name.
        name: Name,
    },
    /// Brings the link called `name` down.
    SetDown {
        /// Interface name.
        name: Name,
    },
    /// Sets the MTU of the link called `name`.
    SetMtu {
        /// Interface name.
        name: Name,
        /// Maximum transmission unit in bytes.
        mtu: u32,
    },
    /// Brings the link called `name` up.
    SetUp {
        /// Interface name.
        name: Name,
    },
}

impl LinkEffect {
    /// Returns the identity of this effect.
    #[must_use = "the caller needs the effect identity"]
    pub const fn id(self) -> EffectId {
        match self {
            Self::Delete { .. } => EffectId::Delete,
            Self::EnsureDummy { .. } => EffectId::EnsureDummy,
            Self::SetDown { .. } => EffectId::SetDown,
            Self::SetMtu { .. } => EffectId::SetMtu,
            Self::SetUp { .. } => EffectId::SetUp,
        }
    }

    /// Returns the interface name the effect acts on.
    #[must_use = "the caller needs the interface name"]
    pub const fn name(self) -> Name {
        match self {
            Self::Delete { name }
            | Self::EnsureDummy { name }
            | Self::SetDown { name }
            | Self::SetMtu { name, .. }
            | Self::SetUp { name } => name,
        }
    }
}

impl AnyEffect for LinkEffect {
    fn summary(&self) -> EffectSummary {
        EffectSummary {
            kind: match *self {
                Self::Delete { .. } => "delete",
                Self::EnsureDummy { .. } => "ensure-dummy",
                Self::SetDown { .. } => "set-down",
                Self::SetMtu { .. } => "set-mtu",
                Self::SetUp { .. } => "set-up",
            },
        }
    }
}
