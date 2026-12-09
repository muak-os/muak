//! Shared GPT planning.

use super::error::{GptError, PlacementError, Result};
use super::layout::{ALIGN_1_MIB_SECTORS, PlacementRequest};
use super::table::geometry::primary_gpt_region_size;
use super::table::{ENTRIES_BYTES, Table};

/// The standard 512-byte sector size used across Muak disk images.
pub const SECTOR_SIZE: u64 = 512;

/// The standard 1 MiB partition alignment in bytes.
pub const ALIGN_1_MIB_BYTES: u64 = ALIGN_1_MIB_SECTORS.saturating_mul(SECTOR_SIZE);

/// Returns the size in bytes of the primary GPT region for the given sector size.
#[must_use = "callers need the size to place the first partition"]
pub fn primary_gpt_size(sector_size: u64) -> u64 {
    primary_gpt_region_size(sector_size)
}

/// Finds the smallest sector count, growing in `step_sectors` steps from
/// `base_sectors`, where `request` can be placed on a GPT with the given geometry.
///
/// # Errors
///
/// Returns an error when table creation fails, placement fails for a reason
/// other than "does not fit", or the sector count overflows while growing.
pub fn smallest_disk(
    base_sectors: u64,
    sector_size: u64,
    step_sectors: u64,
    disk_guid: [u8; 16],
    request: &PlacementRequest<'_>,
) -> Result<u64> {
    let mut sector_count = base_sectors;
    let mut entries = [0_u8; ENTRIES_BYTES];
    loop {
        let mut table = Table::create(&mut entries, sector_count, sector_size, disk_guid)?;
        match request.place(&mut table, sector_size) {
            Ok(_) => return Ok(sector_count),
            Err(GptError::Placement(_)) => {
                sector_count = sector_count
                    .checked_add(step_sectors)
                    .ok_or_else(growth_overflow_error)?;
            }
            Err(err) => return Err(err),
        }
    }
}

const fn growth_overflow_error() -> GptError {
    GptError::Placement(PlacementError::DiskGrowthOverflow)
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use esp::EFI_GUID;

    use super::super::layout::Size;
    use super::super::partition::LINUX_FS_GUID;
    use super::*;

    const DISK_GUID: [u8; 16] = [0xff; 16];

    #[test]
    fn primary_gpt_size_matches_table_geometry() {
        // ARRANGE
        let mut entries = [0_u8; ENTRIES_BYTES];
        let table = Table::create(
            &mut entries,
            ALIGN_1_MIB_SECTORS * 2,
            SECTOR_SIZE,
            DISK_GUID,
        )
        .expect("table must be created");

        // ACT
        let from_table = table.primary_gpt_size();
        let from_plan = primary_gpt_size(SECTOR_SIZE);

        // ASSERT
        assert_eq!(from_table, from_plan);
        assert_eq!(from_plan, 34 * SECTOR_SIZE);
    }

    #[test]
    fn primary_gpt_size_returns_zero_for_zero_sector_size() {
        // ARRANGE / ACT
        let size = primary_gpt_size(0);

        // ASSERT
        assert_eq!(size, 0);
    }

    #[test]
    fn smallest_disk_returns_base_when_partition_fits() {
        // ARRANGE
        let base_sectors = ALIGN_1_MIB_SECTORS * 4;
        let request = PlacementRequest::new(EFI_GUID, [0xaa; 16], "EFI", Size::Bytes(1024 * 1024));

        // ACT
        let disk_sectors = smallest_disk(
            base_sectors,
            SECTOR_SIZE,
            ALIGN_1_MIB_SECTORS,
            DISK_GUID,
            &request,
        )
        .expect("smallest_disk must succeed");

        // ASSERT
        assert_eq!(disk_sectors, base_sectors);
    }

    #[test]
    fn smallest_disk_grows_until_the_partition_fits() {
        // ARRANGE
        let base_sectors = ALIGN_1_MIB_SECTORS * 2;
        let request =
            PlacementRequest::new(EFI_GUID, [0xaa; 16], "EFI", Size::Bytes(3 * 1024 * 1024));

        // ACT
        let disk_sectors = smallest_disk(
            base_sectors,
            SECTOR_SIZE,
            ALIGN_1_MIB_SECTORS,
            DISK_GUID,
            &request,
        )
        .expect("smallest_disk must succeed");

        // ASSERT
        assert!(disk_sectors > base_sectors);
        assert_eq!(disk_sectors.rem_euclid(ALIGN_1_MIB_SECTORS), 0);
    }

    #[test]
    fn smallest_disk_honors_a_custom_growth_step() {
        // ARRANGE
        let base_sectors = ALIGN_1_MIB_SECTORS * 2;
        let request =
            PlacementRequest::new(EFI_GUID, [0xaa; 16], "EFI", Size::Bytes(3 * 1024 * 1024));

        // ACT
        let coarse = smallest_disk(
            base_sectors,
            SECTOR_SIZE,
            ALIGN_1_MIB_SECTORS,
            DISK_GUID,
            &request,
        )
        .expect("1 MiB steps must succeed");
        let fine = smallest_disk(base_sectors, SECTOR_SIZE, 1, DISK_GUID, &request)
            .expect("1-sector steps must succeed");

        // ASSERT
        assert!(fine > base_sectors);
        assert!(
            fine < coarse,
            "a 1-sector growth step must find a smaller disk than 1 MiB steps"
        );
    }

    #[test]
    fn smallest_disk_propagates_table_creation_errors() {
        // ARRANGE
        let base_sectors = 10;
        let request = PlacementRequest::new(EFI_GUID, [0xaa; 16], "EFI", Size::Bytes(1024 * 1024));

        // ACT
        let result = smallest_disk(
            base_sectors,
            SECTOR_SIZE,
            ALIGN_1_MIB_SECTORS,
            DISK_GUID,
            &request,
        );

        // ASSERT
        assert!(matches!(result, Err(GptError::DiskTooSmall { .. })));
    }

    #[test]
    fn smallest_disk_errors_when_sector_count_overflows() {
        // ARRANGE
        let base_sectors = u64::MAX - 1;
        let mut request =
            PlacementRequest::new(LINUX_FS_GUID, [0xaa; 16], "BULK", Size::Bytes(1024 * 1024));
        request.alignment_lba = 1;
        request.start = super::super::layout::Start::AtOrAfter(u64::MAX - 100);

        // ACT
        let result = smallest_disk(
            base_sectors,
            SECTOR_SIZE,
            ALIGN_1_MIB_SECTORS,
            DISK_GUID,
            &request,
        );

        // ASSERT
        assert!(matches!(
            result,
            Err(GptError::Placement(PlacementError::DiskGrowthOverflow))
        ));
    }
}
