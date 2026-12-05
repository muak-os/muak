//! 802.1Q VLAN identifier conversions and display.

use core::fmt;

use crate::VlanId;
use crate::error::VlanIdError;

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
