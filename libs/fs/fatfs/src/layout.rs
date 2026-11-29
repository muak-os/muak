//! FAT32 layout selection from a target image size.

use crate::error::{FatError, Result};
use crate::types::{
    FAT_COUNT, FAT_ENTRY_SIZE, FAT32_MIN_CLUSTERS, FatLayout, MAX_IMAGE_SIZE, MIN_IMAGE_SIZE,
    RESERVED_SECTORS, SECTOR_SIZE, align_fat_sectors,
};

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
    let total_sectors = image_size.div_euclid(SECTOR_SIZE);
    let rsvd = RESERVED_SECTORS;
    let spc_values: &[u64] = &[64, 32, 16, 8, 4, 2, 1];
    for &spc in spc_values {
        let result = test_spc(spc, total_sectors, rsvd, 0);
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

fn test_spc(spc: u64, total_sectors: u64, rsvd: u64, root_secs: u64) -> Option<(u64, u64, u64)> {
    let data_sectors = total_sectors.saturating_sub(rsvd);
    let total_clusters = data_sectors.div_euclid(spc);
    if total_clusters == 0 {
        return None;
    }
    let fat_entries = total_clusters.saturating_add(2);
    let fat_bytes = fat_entries.checked_mul(FAT_ENTRY_SIZE)?;
    let fat_sectors = fat_bytes
        .next_multiple_of(SECTOR_SIZE)
        .div_euclid(SECTOR_SIZE);
    let fat_sectors = align_fat_sectors(fat_sectors, rsvd);
    let actual_data_sectors = data_sectors
        .saturating_sub(fat_sectors.saturating_mul(FAT_COUNT))
        .saturating_sub(root_secs);
    let final_clusters = actual_data_sectors.div_euclid(spc);
    if final_clusters == 0 {
        return None;
    }

    Some((fat_sectors, final_clusters, spc))
}

#[cfg(test)]
mod tests {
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
            let data_offset = layout
                .reserved_sectors
                .saturating_add(FAT_COUNT.saturating_mul(layout.fat_sectors))
                .saturating_mul(SECTOR_SIZE);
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
        let data_offset = layout
            .reserved_sectors
            .saturating_add(FAT_COUNT.saturating_mul(layout.fat_sectors))
            .saturating_mul(SECTOR_SIZE);
        assert_eq!(
            data_offset.rem_euclid(DATA_ALIGN_BYTES),
            0,
            "the minimum image data region must start on a page boundary"
        );
    }

    #[test]
    fn compute_layout_rejects_volumes_above_fat32_ceiling() {
        // ARRANGE
        let oversized = MAX_IMAGE_SIZE.saturating_add(SECTOR_SIZE);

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
            MIN_IMAGE_SIZE.saturating_sub(1),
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
        // Fewer sectors than the reserved area, and a data region smaller than both FAT copies.
        let no_data_sectors = (64, 4);
        let no_data_after_fat = (1, RESERVED_SECTORS.saturating_add(4));

        // ACT
        let without_room = test_spc(no_data_sectors.0, no_data_sectors.1, RESERVED_SECTORS, 0);
        let without_fat_room = test_spc(
            no_data_after_fat.0,
            no_data_after_fat.1,
            RESERVED_SECTORS,
            0,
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
}
