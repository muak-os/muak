//! FAT table emission.

use std::io::Write;

use crate::cluster::ClusterMap;
use crate::error::Result;
use crate::sector::{self, SECTOR_BYTES, Sink};
use crate::types::{FAT_ENTRY_SIZE, FAT32_EOC, FatLayout, ROOT_CLUSTER, SECTOR_SIZE};

/// Streams one FAT copy, including the reserved entries and the zero tail.
///
/// Chain starts are ascending and never below `2`, as guaranteed by
/// `assign_clusters`.
pub(crate) fn emit<W: Write>(
    writer: &mut W,
    map: &ClusterMap<'_>,
    layout: &FatLayout,
) -> Result<()> {
    let total_entries = layout.data_cluster_count.wrapping_add(2);
    let fat_bytes = layout.fat_sectors.wrapping_mul(SECTOR_SIZE);
    let mut sink = Sink::new(writer);
    sink.push(&0x0FFF_FFF8_u32.to_le_bytes())?;
    sink.push(&FAT32_EOC.to_le_bytes())?;
    let mut next = 2_u64;
    for i in 0..map.dir_len() {
        let start = u64::from(map.dir_start(i).unwrap_or(0));
        let count = u64::from(map.dir_count(i).unwrap_or(0));
        emit_chain(&mut sink, &mut next, start, count)?;
    }
    for i in 0..map.file_len() {
        let start = u64::from(map.file_start(i).unwrap_or(ROOT_CLUSTER));
        let count = map.file_count(i).unwrap_or(0);
        emit_chain(&mut sink, &mut next, start, count)?;
    }
    push_zeroes(&mut sink, total_entries.saturating_sub(next))?;
    let written = sink.finish()?;
    debug_assert!(written <= fat_bytes, "the FAT copy must fit its sectors");
    sector::write_zeros(writer, fat_bytes.saturating_sub(written))?;

    Ok(())
}

fn emit_chain<W: Write>(
    sink: &mut Sink<'_, W>,
    next: &mut u64,
    start: u64,
    count: u64,
) -> Result<()> {
    debug_assert!(
        start >= *next,
        "FAT chains must be ascending and non-overlapping"
    );
    push_zeroes(sink, start.saturating_sub(*next))?;
    for j in 0..count {
        let value = if j.wrapping_add(1) < count {
            u32::try_from(start.wrapping_add(j).wrapping_add(1)).unwrap_or(FAT32_EOC)
        } else {
            FAT32_EOC
        };
        sink.push(&value.to_le_bytes())?;
    }
    *next = start.saturating_add(count);

    Ok(())
}

fn push_zeroes<W: Write>(sink: &mut Sink<'_, W>, entries: u64) -> Result<()> {
    let sector = u64::try_from(SECTOR_BYTES).unwrap_or(u64::MAX);
    let zeros = [0_u8; SECTOR_BYTES];
    let mut rem = entries.wrapping_mul(FAT_ENTRY_SIZE);
    while rem > 0 {
        let chunk = rem.min(sector);
        let n = usize::try_from(chunk).unwrap_or(SECTOR_BYTES);
        sink.push(zeros.get(..n).unwrap_or(&[]))?;
        rem = rem.saturating_sub(chunk);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::ClusterRegions;

    fn sample_map<'w>(
        dir_starts: &'w mut [u64],
        dir_counts: &'w mut [u64],
        file_starts: &'w mut [u64],
        file_counts: &'w mut [u64],
    ) -> ClusterMap<'w> {
        let (dirs, files) = (dir_starts.len(), file_starts.len());

        ClusterMap::from_regions(
            ClusterRegions {
                dir_starts,
                dir_counts,
                file_starts,
                file_counts,
            },
            dirs,
            files,
        )
    }

    #[test]
    fn emit_writes_the_entries_and_the_zero_tail() {
        // ARRANGE
        let (mut dir_starts, mut dir_counts) = ([2_u64], [3_u64]);
        let (mut file_starts, mut file_counts) = ([5_u64], [1_u64]);
        let map = sample_map(
            &mut dir_starts,
            &mut dir_counts,
            &mut file_starts,
            &mut file_counts,
        );
        let layout = FatLayout {
            total_sectors: 520,
            reserved_sectors: 8,
            fat_sectors: 1,
            spc: 1,
            data_cluster_count: 8,
        };
        let mut out = Vec::new();

        // ACT
        emit(&mut out, &map, &layout).expect("emit must succeed");

        // ASSERT
        let entries = [
            0x0FFF_FFF8_u32,
            FAT32_EOC,
            3,
            4,
            FAT32_EOC,
            FAT32_EOC,
            0,
            0,
            0,
            0,
        ];
        assert_eq!(out.len(), 512, "one FAT sector");
        for (index, &entry) in entries.iter().enumerate() {
            let offset = index.saturating_mul(4);
            assert_eq!(
                out.get(offset..offset.saturating_add(4)),
                Some(&entry.to_le_bytes()[..]),
                "entry {index}"
            );
        }
        assert!(
            out.get(40..)
                .is_some_and(|tail| tail.iter().all(|&byte| byte == 0)),
            "the tail must be zero"
        );
    }

    #[test]
    fn emit_links_interior_clusters() {
        // ARRANGE
        let (mut dir_starts, mut dir_counts) = ([2_u64], [1_u64]);
        let (mut file_starts, mut file_counts) = ([5_u64], [3_u64]);
        let map = sample_map(
            &mut dir_starts,
            &mut dir_counts,
            &mut file_starts,
            &mut file_counts,
        );
        let layout = FatLayout {
            total_sectors: 32,
            reserved_sectors: 8,
            fat_sectors: 1,
            spc: 1,
            data_cluster_count: 8,
        };
        let mut out = Vec::new();

        // ACT
        emit(&mut out, &map, &layout).expect("emit must succeed");

        // ASSERT
        let entries = [0x0FFF_FFF8_u32, FAT32_EOC, FAT32_EOC, 0, 0, 6, 7, FAT32_EOC];
        assert_eq!(out.len(), 512, "one FAT sector");
        for (index, &entry) in entries.iter().enumerate() {
            let offset = index.saturating_mul(4);
            assert_eq!(
                out.get(offset..offset.saturating_add(4)),
                Some(&entry.to_le_bytes()[..]),
                "entry {index}"
            );
        }
        assert!(
            out.get(32..)
                .is_some_and(|tail| tail.iter().all(|&byte| byte == 0)),
            "the tail must be zero"
        );
    }

    #[test]
    fn emit_tolerates_zero_count_chains_and_gaps() {
        // ARRANGE
        // Synthetic map: `assign_clusters` never leaves gaps, but zero-count
        // chains are real (0-byte files).
        let (mut dir_starts, mut dir_counts) = ([2_u64], [1_u64]);
        let (mut file_starts, mut file_counts) = ([5_u64, 6], [0_u64, 1]);
        let map = sample_map(
            &mut dir_starts,
            &mut dir_counts,
            &mut file_starts,
            &mut file_counts,
        );
        let layout = FatLayout {
            total_sectors: 32,
            reserved_sectors: 8,
            fat_sectors: 1,
            spc: 1,
            data_cluster_count: 8,
        };
        let mut out = Vec::new();

        // ACT
        emit(&mut out, &map, &layout).expect("emit must succeed");

        // ASSERT
        let entries = [0x0FFF_FFF8_u32, FAT32_EOC, FAT32_EOC, 0, 0, 0, FAT32_EOC, 0];
        assert_eq!(out.len(), 512, "one FAT sector");
        for (index, &entry) in entries.iter().enumerate() {
            let offset = index.saturating_mul(4);
            assert_eq!(
                out.get(offset..offset.saturating_add(4)),
                Some(&entry.to_le_bytes()[..]),
                "entry {index}"
            );
        }
        assert!(
            out.get(32..)
                .is_some_and(|tail| tail.iter().all(|&byte| byte == 0)),
            "the bytes after the entries must be zero"
        );
    }
}
