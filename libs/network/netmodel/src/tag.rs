//! 802.1Q VLAN identifiers and configuration.

use core::fmt;

use crate::Name;
use crate::error::VlanIdError;

/// A validated 802.1Q VLAN identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "u16"))]
pub struct VlanId(u16);

/// VLAN-specific configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VlanConfig {
    /// Name of the link the VLAN is stacked on.
    pub parent: Name,
    /// VLAN identifier carried by the link.
    pub id: VlanId,
}

impl VlanId {
    /// Smallest usable VLAN identifier.
    pub const MIN: u16 = 1;

    /// Largest usable VLAN identifier.
    pub const MAX: u16 = 4094;

    /// Returns the numeric VLAN identifier.
    #[must_use = "callers need the identifier to configure the link"]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for VlanId {
    type Error = VlanIdError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        if (Self::MIN..=Self::MAX).contains(&value) {
            return Ok(Self(value));
        }

        Err(VlanIdError::OutOfRange(value))
    }
}

impl fmt::Display for VlanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
