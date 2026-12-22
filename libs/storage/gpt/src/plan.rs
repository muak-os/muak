//! Shared GPT planning.

use super::error::{GptError, PlacementError, Result};
use super::layout::{ALIGN_1_MIB_SECTORS, PlacementRequest, Size, Start};
use super::table::geometry::{
    entries_sector_count, first_usable_lba_for, primary_gpt_region_size, validate_sector_size,
};
use super::table::{ENTRIES_BYTES, Table};

/// The standard 512-byte sector size used across disk images.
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
/// The answer is derived in closed form from the empty-table geometry, so the
/// common path builds one probe table; the growth loop only runs when the
/// derivation cannot decide or its candidate is rejected.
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
    let candidate = match closed_form(base_sectors, sector_size, step_sectors, request) {
        Ok(Some(candidate)) => candidate,
        Ok(None) => {
            return grow_in_steps(base_sectors, sector_size, step_sectors, disk_guid, request);
        }
        Err(overflow) => {
            return Err(base_error_or(
                overflow,
                base_sectors,
                sector_size,
                disk_guid,
                request,
            ));
        }
    };

    if place_at(candidate, sector_size, disk_guid, request).is_ok() {
        return Ok(candidate);
    }

    // A rejected candidate means the derived geometry is off, so the grow loop
    // stays authoritative and reports the real error.
    grow_in_steps(base_sectors, sector_size, step_sectors, disk_guid, request)
}

// The grow loop checks the base disk before it can overflow, so a rejected name or
// slot there outranks the growth overflow the closed form already found.
fn base_error_or(
    overflow: GptError,
    base_sectors: u64,
    sector_size: u64,
    disk_guid: [u8; 16],
    request: &PlacementRequest<'_>,
) -> GptError {
    match place_at(base_sectors, sector_size, disk_guid, request) {
        Err(err) if !matches!(err, GptError::Placement(_)) => err,
        _ => overflow,
    }
}

fn closed_form(
    base_sectors: u64,
    sector_size: u64,
    step_sectors: u64,
    request: &PlacementRequest<'_>,
) -> Result<Option<u64>> {
    let Some(required) = required_sector_count(base_sectors, sector_size, request) else {
        return Ok(None);
    };
    let gap = required.saturating_sub(base_sectors);
    if gap == 0 {
        return Ok(Some(base_sectors));
    }
    if step_sectors == 0 {
        return Ok(None);
    }
    let steps = gap.div_ceil(step_sectors);
    let grown = steps
        .checked_mul(step_sectors)
        .and_then(|delta| base_sectors.checked_add(delta))
        .ok_or_else(growth_overflow_error)?;

    Ok(Some(grown))
}

fn required_sector_count(
    base_sectors: u64,
    sector_size: u64,
    request: &PlacementRequest<'_>,
) -> Option<u64> {
    validate_sector_size(sector_size).ok()?;
    let first_usable = first_usable_lba_for(sector_size);
    // A base below the first usable LBA never creates a table, so leave it to the
    // grow loop to surface its DiskTooSmall error.
    if base_sectors < first_usable {
        return None;
    }
    let start = start_lba(request.start, first_usable, request.alignment_lba)?;
    if start < first_usable {
        return None;
    }
    let end = match request.size {
        Size::FillToLastUsable => start,
        Size::Bytes(bytes) => end_lba(start, bytes.div_ceil(sector_size))?,
        Size::Lbas(lbas) => end_lba(start, lbas)?,
    };

    end.checked_add(entries_sector_count(sector_size))?
        .checked_add(2)
}

const fn start_lba(anchor: Start, first_usable: u64, alignment: u64) -> Option<u64> {
    let lba = match anchor {
        Start::FirstUsable | Start::AfterLastUsed => first_usable,
        Start::AtOrAfter(lba) => lba,
        Start::AfterPartition(_) => return None,
    };

    lba.checked_next_multiple_of(alignment)
}

const fn end_lba(start: u64, lbas: u64) -> Option<u64> {
    if lbas == 0 {
        return None;
    }

    start.checked_add(lbas.saturating_sub(1))
}

fn place_at(
    sector_count: u64,
    sector_size: u64,
    disk_guid: [u8; 16],
    request: &PlacementRequest<'_>,
) -> Result<()> {
    let mut entries = [0_u8; ENTRIES_BYTES];
    let mut table = Table::create(&mut entries, sector_count, sector_size, disk_guid)?;
    request.place(&mut table, sector_size).map(|_| ())
}

fn grow_in_steps(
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
mod tests {
    use esp::EFI_GUID;

    use super::super::layout::{Size, Slot};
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
    fn smallest_disk_returns_the_exact_required_sector_count() {
        // ARRANGE
        let base_sectors = ALIGN_1_MIB_SECTORS;
        let request = PlacementRequest::new(LINUX_FS_GUID, [0xaa; 16], "BULK", Size::Lbas(1));

        // ACT
        let disk_sectors = smallest_disk(base_sectors, SECTOR_SIZE, 1, DISK_GUID, &request)
            .expect("smallest_disk must succeed");

        // ASSERT
        assert_eq!(disk_sectors, ALIGN_1_MIB_SECTORS + 34);
        let mut entries = [0_u8; ENTRIES_BYTES];
        let mut too_small = Table::create(&mut entries, disk_sectors - 1, SECTOR_SIZE, DISK_GUID)
            .expect("table must be created");
        assert!(
            request.place(&mut too_small, SECTOR_SIZE).is_err(),
            "one sector less must not hold the partition"
        );
    }

    #[test]
    fn smallest_disk_fits_fill_to_last_usable_in_one_step() {
        // ARRANGE
        let base_sectors = ALIGN_1_MIB_SECTORS;
        let request =
            PlacementRequest::new(LINUX_FS_GUID, [0xaa; 16], "BULK", Size::FillToLastUsable);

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
        assert_eq!(disk_sectors, ALIGN_1_MIB_SECTORS * 2);
    }

    #[test]
    fn smallest_disk_accounts_for_4k_entry_sectors() {
        // ARRANGE
        let base_sectors = 8;
        let mut request =
            PlacementRequest::new(LINUX_FS_GUID, [0xaa; 16], "BULK", Size::Bytes(4096));
        request.alignment_lba = 1;

        // ACT
        let disk_sectors = smallest_disk(base_sectors, 4096, 1, DISK_GUID, &request)
            .expect("smallest_disk must succeed");

        // ASSERT
        assert_eq!(disk_sectors, 12);
    }

    #[test]
    fn smallest_disk_matches_the_step_growth_reference() {
        // ARRANGE
        let base_sectors = ALIGN_1_MIB_SECTORS * 2;
        let cases = [
            (Size::Lbas(1), Start::FirstUsable),
            (Size::Bytes(3 * 1024 * 1024), Start::FirstUsable),
            (Size::FillToLastUsable, Start::FirstUsable),
            (Size::Lbas(700), Start::AtOrAfter(ALIGN_1_MIB_SECTORS * 3)),
            (Size::Bytes(1536), Start::AfterLastUsed),
        ]
        .into_iter()
        .flat_map(|(size, start)| [1, ALIGN_1_MIB_SECTORS].map(|step| (size, start, step)));

        for (size, start, step_sectors) in cases {
            let request =
                PlacementRequest::new(LINUX_FS_GUID, [0xaa; 16], "BULK", size).start(start);

            // ACT
            let planned =
                smallest_disk(base_sectors, SECTOR_SIZE, step_sectors, DISK_GUID, &request)
                    .expect("closed form must succeed");
            let reference =
                grow_in_steps(base_sectors, SECTOR_SIZE, step_sectors, DISK_GUID, &request)
                    .expect("step growth must succeed");

            // ASSERT
            assert_eq!(
                planned, reference,
                "size {size:?} start {start:?} step {step_sectors}"
            );
        }
    }

    #[test]
    fn smallest_disk_keeps_base_errors_over_growth_overflow() {
        // ARRANGE
        let base_sectors = ALIGN_1_MIB_SECTORS;
        let request = PlacementRequest::new(
            LINUX_FS_GUID,
            [0xaa; 16],
            "0123456789012345678901234567890123456",
            Size::Lbas(10),
        );

        // ACT
        let result = smallest_disk(base_sectors, SECTOR_SIZE, u64::MAX, DISK_GUID, &request);

        // ASSERT
        assert!(matches!(result, Err(GptError::NameTooLong { units: 37 })));
    }

    #[test]
    fn smallest_disk_falls_back_when_the_candidate_is_rejected() {
        // ARRANGE
        let base_sectors = ALIGN_1_MIB_SECTORS;
        let request = PlacementRequest::new(LINUX_FS_GUID, [0xaa; 16], "BULK", Size::Lbas(10))
            .slot(Slot::Exact(0));

        // ACT
        let candidate = required_sector_count(base_sectors, SECTOR_SIZE, &request)
            .expect("geometry must derive a candidate");
        let result = smallest_disk(base_sectors, SECTOR_SIZE, 1, DISK_GUID, &request);

        // ASSERT
        assert!(
            candidate > base_sectors,
            "the probe must differ from the base"
        );
        assert!(place_at(candidate, SECTOR_SIZE, DISK_GUID, &request).is_err());
        assert!(matches!(
            result,
            Err(GptError::PartitionNumberOutOfRange(0))
        ));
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
        request.start = Start::AtOrAfter(u64::MAX - 100);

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
