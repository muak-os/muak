//! FAT32 layout selection from a target image size.

use crate::error::{FatError, Result};
use crate::types::{
    DATA_ALIGN_SECTORS, FAT_COUNT, FAT_ENTRY_SIZE, FAT32_MIN_CLUSTERS, FatLayout, MAX_IMAGE_SIZE,
    MIN_IMAGE_SIZE, RESERVED_SECTORS, SECTOR_SIZE,
};
use crate::units::{ClusterId, SectorCount};

pub(crate) fn compute(image_size: u64) -> Result<FatLayout> {
    if image_size > MAX_IMAGE_SIZE {
        return Err(FatError::ImageTooLarge {
            size: image_size,
            max: MAX_IMAGE_SIZE,
        });
    }
    if image_size < MIN_IMAGE_SIZE {
        return Err(FatError::ImageTooSmall);
    }
    let total_sectors = SectorCount::new(image_size.div_euclid(SECTOR_SIZE));
    let rsvd = SectorCount::new(RESERVED_SECTORS);
    let spc_values = [64_u64, 32, 16, 8, 4, 2, 1];
    for &spc in &spc_values {
        let spc = SectorCount::new(spc);
        let result = test_spc(spc, total_sectors, rsvd, SectorCount::new(0));
        let (fat_sectors, final_clusters, _) = match result {
            Some(triple) if triple.1 >= FAT32_MIN_CLUSTERS => triple,
            _ => continue,
        };
        return Ok(FatLayout {
            total_sectors,
            reserved_sectors: rsvd,
            fat_sectors,
            spc,
            data_cluster_count: final_clusters,
        });
    }

    Err(FatError::NoGeometry)
}

fn test_spc(
    spc: SectorCount,
    total_sectors: SectorCount,
    rsvd: SectorCount,
    root_secs: SectorCount,
) -> Option<(SectorCount, u64, SectorCount)> {
    let data_sectors = total_sectors.checked_sub(rsvd)?;
    let total_clusters = data_sectors.get().checked_div(spc.get())?;
    if total_clusters == 0 {
        return None;
    }
    let fat_entries = total_clusters.checked_add(2)?;
    let fat_bytes = fat_entries.checked_mul(FAT_ENTRY_SIZE)?;
    let fat_sectors = fat_bytes.div_ceil(SECTOR_SIZE);
    let fat_sectors = align_fat_sectors(SectorCount::new(fat_sectors), rsvd)?;
    let fats = fat_sectors.checked_mul(FAT_COUNT)?;
    let overhead = SectorCount::new(fats).checked_add(root_secs)?;
    let actual_data_sectors = data_sectors.checked_sub(overhead)?;
    let final_clusters = actual_data_sectors.get().checked_div(spc.get())?;
    if final_clusters == 0 {
        return None;
    }
    let last_cluster = final_clusters.checked_add(1)?;
    ClusterId::try_from(last_cluster).ok()?;

    Some((fat_sectors, final_clusters, spc))
}

/// Rounds `fat_sectors` up so the data region starts on a page boundary.
pub(crate) const fn align_fat_sectors(
    fat_sectors: SectorCount,
    reserved_sectors: SectorCount,
) -> Option<SectorCount> {
    let Some(fats) = fat_sectors.checked_mul(FAT_COUNT) else {
        return None;
    };
    let Some(overhead) = reserved_sectors.checked_add(SectorCount::new(fats)) else {
        return None;
    };
    let Some(aligned) = overhead.get().checked_next_multiple_of(DATA_ALIGN_SECTORS) else {
        return None;
    };
    let Some(pad) = aligned.checked_sub(overhead.get()) else {
        return None;
    };
    let pad_sectors = pad.div_ceil(FAT_COUNT);

    fat_sectors.checked_add(SectorCount::new(pad_sectors))
}

pub(crate) const fn min_image_size() -> u64 {
    let entries_per_sector = SECTOR_SIZE.div_euclid(FAT_ENTRY_SIZE);
    // All bounds are fixed constants, so these saturations are unreachable; they
    // keep the const expression total without panicking.
    let entries_minus_fats = entries_per_sector.saturating_sub(FAT_COUNT);
    let fat_sectors = FAT32_MIN_CLUSTERS
        .saturating_add(2)
        .div_ceil(entries_minus_fats);
    let fat_sectors = match align_fat_sectors(
        SectorCount::new(fat_sectors),
        SectorCount::new(RESERVED_SECTORS),
    ) {
        Some(value) => value.get(),
        None => 0,
    };
    let total_sectors = FAT32_MIN_CLUSTERS
        .saturating_add(RESERVED_SECTORS)
        .saturating_add(FAT_COUNT.saturating_mul(fat_sectors));

    total_sectors.saturating_mul(SECTOR_SIZE)
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use super::*;
    use crate::types::{DATA_ALIGN_BYTES, FAT_COUNT, MIN_IMAGE_SIZE, SECTOR_SIZE};

    #[test]
    fn compute_layout_accepts_the_largest_fat32_volume() {
        // ARRANGE / ACT
        let result = compute(MAX_IMAGE_SIZE);

        // ASSERT
        assert!(result.is_ok(), "the largest FAT32 volume must be accepted");
    }

    #[test]
    fn computed_layout_aligns_the_data_region() {
        // ARRANGE
        let sizes = [
            MIN_IMAGE_SIZE,
            36 * 1024 * 1024,
            512 * 1024 * 1024,
            MAX_IMAGE_SIZE,
        ];

        // ACT
        let layouts: Vec<_> = sizes
            .iter()
            .map(|&size| compute(size).expect("layout must compute"))
            .collect();

        // ASSERT
        for (size, layout) in sizes.iter().zip(&layouts) {
            let fats = layout
                .fat_sectors
                .checked_mul(FAT_COUNT)
                .expect("FAT sectors must fit");
            let data_offset = layout
                .reserved_sectors
                .checked_add(SectorCount::new(fats))
                .and_then(|sectors| sectors.checked_mul(SECTOR_SIZE))
                .expect("data offset must fit");
            assert_eq!(
                data_offset.rem_euclid(DATA_ALIGN_BYTES),
                0,
                "the data region for {size} bytes must start on a page boundary"
            );
        }
    }

    #[test]
    fn minimum_image_size_keeps_an_aligned_fat32_data_region() {
        // ARRANGE / ACT
        let layout = compute(MIN_IMAGE_SIZE).expect("minimum image must compute");

        // ASSERT
        assert!(
            layout.data_cluster_count >= FAT32_MIN_CLUSTERS,
            "the minimum image must stay FAT32"
        );
        let fats = layout
            .fat_sectors
            .checked_mul(FAT_COUNT)
            .expect("FAT sectors must fit");
        let data_offset = layout
            .reserved_sectors
            .checked_add(SectorCount::new(fats))
            .and_then(|sectors| sectors.checked_mul(SECTOR_SIZE))
            .expect("data offset must fit");
        assert_eq!(
            data_offset.rem_euclid(DATA_ALIGN_BYTES),
            0,
            "the minimum image data region must start on a page boundary"
        );
    }

    #[test]
    fn compute_layout_rejects_volumes_above_fat32_ceiling() {
        // ARRANGE
        let oversized = MAX_IMAGE_SIZE
            .checked_add(SECTOR_SIZE)
            .expect("one sector past the ceiling must fit");

        // ACT
        let result = compute(oversized);

        // ASSERT
        assert!(
            matches!(
                result,
                Err(FatError::ImageTooLarge {
                    size,
                    max: MAX_IMAGE_SIZE
                }) if size == oversized
            ),
            "volumes above the FAT32 ceiling must be rejected"
        );
    }

    #[test]
    fn compute_layout_rejects_images_below_the_floor() {
        // ARRANGE
        let undersized = [
            SECTOR_SIZE,
            1024,
            2048,
            4095,
            MIN_IMAGE_SIZE
                .checked_sub(1)
                .expect("minimum image size must be positive"),
        ];

        // ACT / ASSERT
        for size in undersized {
            let result = compute(size);
            assert!(
                matches!(result, Err(FatError::ImageTooSmall)),
                "image of {size} bytes must be rejected"
            );
        }
    }

    #[test]
    fn underflowing_subtractions_fail_closed() {
        // ARRANGE
        let no_data_sectors = (SectorCount::new(64), SectorCount::new(4));
        let no_data_after_fat = (
            SectorCount::new(1),
            SectorCount::new(
                RESERVED_SECTORS
                    .checked_add(4)
                    .expect("reserved plus four sectors must fit"),
            ),
        );

        // ACT
        let without_room = test_spc(
            no_data_sectors.0,
            no_data_sectors.1,
            SectorCount::new(RESERVED_SECTORS),
            SectorCount::new(0),
        );
        let without_fat_room = test_spc(
            no_data_after_fat.0,
            no_data_after_fat.1,
            SectorCount::new(RESERVED_SECTORS),
            SectorCount::new(0),
        );

        // ASSERT
        assert!(
            without_room.is_none(),
            "fewer sectors than the reserved area must not describe a layout"
        );
        assert!(
            without_fat_room.is_none(),
            "a data region smaller than both FAT copies must not describe a layout"
        );
    }

    #[test]
    fn spc_rejects_fat_size_byte_overflow() {
        // ARRANGE
        let spc = SectorCount::new(1);
        let total_sectors = SectorCount::new(u64::MAX);
        let reserved = SectorCount::new(RESERVED_SECTORS);

        // ACT
        let result = test_spc(spc, total_sectors, reserved, SectorCount::new(0));

        // ASSERT
        assert!(
            result.is_none(),
            "FAT byte arithmetic overflow must reject the candidate"
        );
    }
}
