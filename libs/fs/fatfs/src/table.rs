//! FAT table emission.

use core::io::Write;

use crate::cluster::Map;
use crate::error::{FatError, Result};
use crate::sector::{self, BYTES, Sink};
use crate::types::{
    FAT_ENTRY_SIZE, FAT32_EOC, FatLayout, ROOT_CLUSTER, SECTOR_SIZE, image_overflow,
};
use crate::units::ClusterId;

/// Streams one FAT copy, including the reserved entries and the zero tail.
pub(crate) fn emit<W: Write>(writer: &mut W, map: &Map<'_>, layout: &FatLayout) -> Result<()> {
    let total_entries = layout
        .data_cluster_count
        .checked_add(2)
        .ok_or(FatError::ClusterOverflow)?;
    let fat_bytes = layout
        .fat_sectors
        .checked_mul(SECTOR_SIZE)
        .ok_or_else(image_overflow)?;
    let mut sink = Sink::new(writer);
    sink.push(&0x0FFF_FFF8_u32.to_le_bytes())?;
    sink.push(&FAT32_EOC.to_le_bytes())?;
    let mut next = ROOT_CLUSTER;
    for i in 0..map.dir_len() {
        let start = map.dir_start(i).ok_or(FatError::ClusterIndexOutOfRange)?;
        let count = u64::from(map.dir_count(i).ok_or(FatError::ClusterCountOverflow)?);
        emit_chain(&mut sink, &mut next, start, count)?;
    }
    for i in 0..map.file_len() {
        let start = map.file_start(i).ok_or(FatError::ClusterIndexOutOfRange)?;
        let count = map.file_count(i).ok_or(FatError::ClusterOverflow)?;
        emit_chain(&mut sink, &mut next, start, count)?;
    }
    let tail_entries = total_entries
        .checked_sub(u64::from(next.get()))
        .ok_or(FatError::ClusterOverflow)?;
    push_zeroes(&mut sink, tail_entries)?;
    let written = sink.finish()?;
    let tail_bytes = fat_bytes.checked_sub(written).ok_or_else(image_overflow)?;
    sector::write_zeros(writer, tail_bytes)?;

    Ok(())
}

fn emit_chain<W: Write>(
    sink: &mut Sink<'_, W>,
    next: &mut ClusterId,
    start: ClusterId,
    count: u64,
) -> Result<()> {
    let last = start
        .checked_add(count.saturating_sub(1))
        .ok_or(FatError::ClusterOverflow)?;
    let after = start.checked_add(count).ok_or(FatError::ClusterOverflow)?;
    let gap = start
        .get()
        .checked_sub(next.get())
        .ok_or(FatError::ClusterOverflow)?;
    push_zeroes(sink, u64::from(gap))?;
    for j in 0..count {
        let cluster = start.checked_add(j).ok_or(FatError::ClusterOverflow)?;
        let value = if cluster == last {
            FAT32_EOC
        } else {
            cluster
                .checked_next()
                .ok_or(FatError::ClusterOverflow)?
                .get()
        };
        sink.push(&value.to_le_bytes())?;
    }
    *next = after;

    Ok(())
}

fn push_zeroes<W: Write>(sink: &mut Sink<'_, W>, entries: u64) -> Result<()> {
    let sector = u64::try_from(BYTES).unwrap_or(u64::MAX);
    let zeros = [0_u8; BYTES];
    let mut rem = entries
        .checked_mul(FAT_ENTRY_SIZE)
        .ok_or(FatError::ClusterOverflow)?;
    while rem > 0 {
        let chunk = rem.min(sector);
        let n = usize::try_from(chunk).unwrap_or(BYTES);
        sink.push(zeros.get(..n).unwrap_or(&[]))?;
        rem = rem.checked_sub(chunk).ok_or(FatError::ClusterOverflow)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use super::*;
    use crate::arena::ClusterRegions;
    use crate::units::SectorCount;

    fn sample_map<'w>(
        dir_starts: &'w mut [u64],
        dir_counts: &'w mut [u64],
        file_starts: &'w mut [u64],
        file_counts: &'w mut [u64],
    ) -> Map<'w> {
        let (dirs, files) = (dir_starts.len(), file_starts.len());

        Map::from_regions(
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
            total_sectors: SectorCount::new(520),
            reserved_sectors: SectorCount::new(8),
            fat_sectors: SectorCount::new(1),
            spc: SectorCount::new(1),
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
            let offset = index * 4;
            assert_eq!(
                out.get(offset..offset + 4),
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
            total_sectors: SectorCount::new(32),
            reserved_sectors: SectorCount::new(8),
            fat_sectors: SectorCount::new(1),
            spc: SectorCount::new(1),
            data_cluster_count: 8,
        };
        let mut out = Vec::new();

        // ACT
        emit(&mut out, &map, &layout).expect("emit must succeed");

        // ASSERT
        let entries = [0x0FFF_FFF8_u32, FAT32_EOC, FAT32_EOC, 0, 0, 6, 7, FAT32_EOC];
        assert_eq!(out.len(), 512, "one FAT sector");
        for (index, &entry) in entries.iter().enumerate() {
            let offset = index * 4;
            assert_eq!(
                out.get(offset..offset + 4),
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
        let (mut dir_starts, mut dir_counts) = ([2_u64], [1_u64]);
        let (mut file_starts, mut file_counts) = ([5_u64, 6], [0_u64, 1]);
        let map = sample_map(
            &mut dir_starts,
            &mut dir_counts,
            &mut file_starts,
            &mut file_counts,
        );
        let layout = FatLayout {
            total_sectors: SectorCount::new(32),
            reserved_sectors: SectorCount::new(8),
            fat_sectors: SectorCount::new(1),
            spc: SectorCount::new(1),
            data_cluster_count: 8,
        };
        let mut out = Vec::new();

        // ACT
        emit(&mut out, &map, &layout).expect("emit must succeed");

        // ASSERT
        let entries = [0x0FFF_FFF8_u32, FAT32_EOC, FAT32_EOC, 0, 0, 0, FAT32_EOC, 0];
        assert_eq!(out.len(), 512, "one FAT sector");
        for (index, &entry) in entries.iter().enumerate() {
            let offset = index * 4;
            assert_eq!(
                out.get(offset..offset + 4),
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

    #[test]
    fn emit_rejects_cluster_ids_above_the_fat32_range() {
        // ARRANGE
        let (mut dir_starts, mut dir_counts) = ([0x0FFF_FFF7_u64], [1_u64]);
        let (mut file_starts, mut file_counts) = ([0_u64; 0], [0_u64; 0]);
        let map = sample_map(
            &mut dir_starts,
            &mut dir_counts,
            &mut file_starts,
            &mut file_counts,
        );
        let layout = FatLayout {
            total_sectors: SectorCount::new(32),
            reserved_sectors: SectorCount::new(8),
            fat_sectors: SectorCount::new(1),
            spc: SectorCount::new(1),
            data_cluster_count: 8,
        };
        let mut out = Vec::new();

        // ACT
        let result = emit(&mut out, &map, &layout);

        // ASSERT
        assert!(matches!(result, Err(FatError::ClusterIndexOutOfRange)));
    }

    #[test]
    fn emit_rejects_chain_links_past_the_fat32_range() {
        // ARRANGE
        let (mut dir_starts, mut dir_counts) = ([0x0FFF_FFF6_u64], [2_u64]);
        let (mut file_starts, mut file_counts) = ([0_u64; 0], [0_u64; 0]);
        let map = sample_map(
            &mut dir_starts,
            &mut dir_counts,
            &mut file_starts,
            &mut file_counts,
        );
        let layout = FatLayout {
            total_sectors: SectorCount::new(32),
            reserved_sectors: SectorCount::new(8),
            fat_sectors: SectorCount::new(1),
            spc: SectorCount::new(1),
            data_cluster_count: 0x0FFF_FFF6,
        };
        let mut out = Vec::new();

        // ACT
        let result = emit(&mut out, &map, &layout);

        // ASSERT
        assert!(matches!(result, Err(FatError::ClusterOverflow)));
        assert!(
            out.is_empty(),
            "an invalid chain must be rejected before streaming its zero gap"
        );
    }
}
