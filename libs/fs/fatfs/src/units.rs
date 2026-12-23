//! Typed checked units for FAT32 geometry and cluster arithmetic.

use crate::error::FatError;

/// Largest data cluster number a FAT32 chain may reference.
const MAX_CLUSTER: u32 = 0x0FFF_FFF6;

/// A cluster number in a FAT32 allocation chain.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClusterId(u32);

/// A count of 512-byte FAT sectors.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SectorCount(u64);

impl ClusterId {
    /// Wraps a raw cluster number.
    ///
    /// Callers must only pass cluster numbers at or below the FAT32 limit; use
    /// [`TryFrom<u64>`] for values derived from arithmetic.
    #[must_use = "the cluster id must be used in chain arithmetic"]
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    /// Returns the raw cluster number.
    #[must_use = "the raw cluster number is needed for on-disk fields"]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Adds `count` clusters, returning `None` when the result leaves the valid
    /// FAT32 cluster range.
    #[must_use = "the caller must handle the overflow case"]
    pub fn checked_add(self, count: u64) -> Option<Self> {
        let value = u64::from(self.0).checked_add(count)?;

        Self::try_from(value).ok()
    }

    /// Advances one cluster, returning `None` at the FAT32 cluster limit.
    #[must_use = "the caller must handle the overflow case"]
    pub fn checked_next(self) -> Option<Self> {
        self.checked_add(1)
    }
}

impl TryFrom<u64> for ClusterId {
    type Error = FatError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        if value > u64::from(MAX_CLUSTER) {
            return Err(FatError::ClusterIndexOutOfRange);
        }

        let cluster =
            u32::try_from(value).map_err(|_conversion_error| FatError::ClusterIndexOutOfRange)?;

        Ok(Self(cluster))
    }
}

impl SectorCount {
    /// Wraps a raw sector count.
    #[must_use = "the sector count must be used in geometry arithmetic"]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw sector count.
    #[must_use = "the raw count is needed for byte conversions"]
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

    /// Divides the count by `divisor`, returning `None` when the divisor is zero.
    #[must_use = "the caller must handle the zero divisor"]
    pub const fn checked_div(self, divisor: u64) -> Option<Self> {
        match self.0.checked_div(divisor) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cluster_id_rejects_values_past_the_fat32_limit() {
        // ARRANGE
        let last = u64::from(MAX_CLUSTER);
        let past = last + 1;

        // ACT
        let accepted = ClusterId::try_from(last);
        let rejected = ClusterId::try_from(past);

        // ASSERT
        assert_eq!(accepted.ok().map(ClusterId::get), Some(MAX_CLUSTER));
        assert!(matches!(rejected, Err(FatError::ClusterIndexOutOfRange)));
    }

    #[test]
    fn cluster_checked_add_stops_at_the_limit() {
        // ARRANGE
        let last = ClusterId::new(MAX_CLUSTER);

        // ACT
        let next = last.checked_next();
        let stepped = ClusterId::new(1).checked_add(2);

        // ASSERT
        assert!(next.is_none());
        assert_eq!(stepped.map(ClusterId::get), Some(3));
    }

    #[test]
    fn sector_count_checked_arithmetic_reports_overflow_and_underflow() {
        // ARRANGE
        let top = SectorCount::new(u64::MAX);
        let one = SectorCount::new(1);

        // ACT
        let added = top.checked_add(one);
        let subbed = SectorCount::new(0).checked_sub(one);
        let multiplied = SectorCount::new(u64::MAX).checked_mul(512);

        // ASSERT
        assert!(added.is_none());
        assert!(subbed.is_none());
        assert!(multiplied.is_none());
        assert_eq!(
            SectorCount::new(2).checked_add(one),
            Some(SectorCount::new(3))
        );
        assert_eq!(
            SectorCount::new(3).checked_sub(one),
            Some(SectorCount::new(2))
        );
        assert_eq!(SectorCount::new(2).checked_mul(512), Some(1024));
    }
}
