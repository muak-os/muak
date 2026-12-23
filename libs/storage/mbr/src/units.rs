//! Typed checked units for on-disk storage arithmetic.

use crate::error::MbrError;

/// Width of an on-disk MBR LBA or sector count field.
const FIELD_MAX: u64 = 0xFFFF_FFFF;

/// A logical block address on a block device.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lba(u64);

/// A count of whole blocks on a block device.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SectorCount(u64);

impl Lba {
    /// Wraps a raw logical block address.
    #[must_use = "the LBA must be used in disk arithmetic"]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw logical block address.
    #[must_use = "the raw LBA is needed for byte conversions and encoding"]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Adds `sectors` blocks, returning `None` on overflow.
    #[must_use = "the caller must handle the overflow case"]
    pub const fn checked_add(self, sectors: SectorCount) -> Option<Self> {
        match self.0.checked_add(sectors.0) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Subtracts `sectors` blocks, returning `None` on underflow.
    #[must_use = "the caller must handle the underflow case"]
    pub const fn checked_sub(self, sectors: SectorCount) -> Option<Self> {
        match self.0.checked_sub(sectors.0) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Returns the byte offset of this LBA for `sector_size`-byte sectors.
    #[must_use = "the caller must handle the overflow case"]
    pub const fn checked_byte_offset(self, sector_size: u64) -> Option<u64> {
        self.0.checked_mul(sector_size)
    }

    /// Converts the LBA to a 32-bit MBR field.
    ///
    /// # Errors
    ///
    /// Returns [`MbrError::FieldOutOfRange`] when the address does not fit 32 bits.
    pub fn to_u32(self) -> Result<u32, MbrError> {
        if self.0 > FIELD_MAX {
            return Err(MbrError::FieldOutOfRange(self.0));
        }

        u32::try_from(self.0).map_err(|_conversion_error| MbrError::FieldOutOfRange(self.0))
    }
}

impl SectorCount {
    /// Wraps a raw sector count.
    #[must_use = "the sector count must be used in disk arithmetic"]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw sector count.
    #[must_use = "the raw count is needed for byte conversions and encoding"]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Adds `other` sectors, returning `None` on overflow.
    #[must_use = "the caller must handle the overflow case"]
    pub const fn checked_add(self, other: Self) -> Option<Self> {
        match self.0.checked_add(other.0) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Subtracts `other` sectors, returning `None` on underflow.
    #[must_use = "the caller must handle the underflow case"]
    pub const fn checked_sub(self, other: Self) -> Option<Self> {
        match self.0.checked_sub(other.0) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Multiplies the count by `factor`, returning `None` on overflow.
    #[must_use = "the caller must handle the overflow case"]
    pub const fn checked_mul(self, factor: u64) -> Option<u64> {
        self.0.checked_mul(factor)
    }

    /// Converts the count to a 32-bit MBR field.
    ///
    /// # Errors
    ///
    /// Returns [`MbrError::FieldOutOfRange`] when the count does not fit 32 bits.
    pub fn to_u32(self) -> Result<u32, MbrError> {
        if self.0 > FIELD_MAX {
            return Err(MbrError::FieldOutOfRange(self.0));
        }

        u32::try_from(self.0).map_err(|_conversion_error| MbrError::FieldOutOfRange(self.0))
    }
}

impl From<u32> for Lba {
    fn from(value: u32) -> Self {
        Self(u64::from(value))
    }
}

impl From<u32> for SectorCount {
    fn from(value: u32) -> Self {
        Self(u64::from(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lba_checked_arithmetic_reports_overflow_and_underflow() {
        // ARRANGE
        let top = Lba::new(u64::MAX);
        let one = SectorCount::new(1);

        // ACT
        let added = top.checked_add(one);
        let subbed = Lba::new(0).checked_sub(one);

        // ASSERT
        assert!(added.is_none());
        assert!(subbed.is_none());
        assert_eq!(Lba::new(1).checked_add(one), Some(Lba::new(2)));
        assert_eq!(Lba::new(2).checked_sub(one), Some(Lba::new(1)));
    }

    #[test]
    fn sector_count_checked_arithmetic_reports_overflow_and_underflow() {
        // ARRANGE
        let top = SectorCount::new(u64::MAX);
        let one = SectorCount::new(1);

        // ACT
        let added = top.checked_add(one);
        let subbed = SectorCount::new(0).checked_sub(one);
        let multiplied = SectorCount::new(u64::MAX).checked_mul(2);

        // ASSERT
        assert!(added.is_none());
        assert!(subbed.is_none());
        assert!(multiplied.is_none());
        assert_eq!(SectorCount::new(2).checked_mul(512), Some(1024));
    }

    #[test]
    fn to_u32_rejects_values_beyond_the_mbr_field() {
        // ARRANGE
        let too_big = u64::from(u32::MAX) + 1;

        // ACT
        let lba = Lba::new(too_big).to_u32();
        let count = SectorCount::new(too_big).to_u32();

        // ASSERT
        assert!(matches!(lba, Err(MbrError::FieldOutOfRange(value)) if value == too_big));
        assert!(matches!(
            count,
            Err(MbrError::FieldOutOfRange(value)) if value == too_big
        ));
        assert_eq!(Lba::new(u64::from(u32::MAX)).to_u32().ok(), Some(u32::MAX));
    }
}
