//! FAT directory data construction.

use core::io::Write;

use crate::cluster::Map;
use crate::error::{FatError, Result};
use crate::name::alias::Aliases;
use crate::name::entry;
use crate::sector::Sink;
use crate::tree::{DirIndex, Kind};
use crate::types::{ATTR_ARCHIVE, ATTR_DIRECTORY, FileMeta, ROOT_CLUSTER, VolumeLabel};
use crate::units::ClusterId;

// Index of the root directory in a `DirIndex`.
const ROOT_INDEX: usize = 0;

/// Streams the entry bytes of one directory and returns the byte count.
pub(crate) fn emit<'a, W: Write>(
    writer: &mut W,
    files: &'a [FileMeta<'a>],
    tree: &DirIndex<'_>,
    map: &Map<'_>,
    aliases: &Aliases<'_>,
    label: VolumeLabel,
    dir_index: usize,
) -> Result<u64> {
    let own = map.dir_start(dir_index).unwrap_or(ROOT_CLUSTER);
    let parent = parent_cluster(tree, map, dir_index);
    let mut sink = Sink::new(writer);
    if dir_index == ROOT_INDEX {
        let label = entry::volume_label(label.as_bytes())?;
        sink.push(&label)?;
    } else {
        let dots = entry::dot_entries(own.get(), parent.get())?;
        sink.push(&dots)?;
    }
    let shorts = aliases.for_dir(dir_index);
    for ((name, kind), alias) in tree.entries(files, dir_index).zip(shorts) {
        let (attr, cluster, size) = match kind {
            Kind::Directory(index) => (
                ATTR_DIRECTORY,
                map.dir_start(index).unwrap_or(ROOT_CLUSTER),
                0,
            ),
            Kind::File(index) => {
                let size = files.get(index).map_or(0, |file| file.size);
                (
                    ATTR_ARCHIVE,
                    map.file_start(index).unwrap_or(ROOT_CLUSTER),
                    u32::try_from(size).map_err(|_conversion_error| FatError::FileTooLarge {
                        size,
                        max: u64::from(u32::MAX),
                    })?,
                )
            }
        };
        for encoded in entry::entries(name, &alias, attr, cluster.get(), size) {
            sink.push(&encoded?)?;
        }
    }

    sink.finish()
}

/// Predicted byte size of one directory, including the root volume label.
pub(crate) fn size_of<'a>(
    tree: &DirIndex<'_>,
    files: &'a [FileMeta<'a>],
    aliases: &Aliases<'_>,
    dir_index: usize,
) -> Result<u64> {
    let shorts = aliases.for_dir(dir_index);
    let entries = tree.entries(files, dir_index).zip(shorts).try_fold(
        0_u64,
        |total, ((name, _), alias)| {
            total
                .checked_add(entry::bytes_len(name, &alias))
                .ok_or_else(crate::types::image_overflow)
        },
    )?;
    let header = if dir_index == ROOT_INDEX {
        entry::LEN
    } else {
        entry::LEN
            .checked_mul(2)
            .ok_or_else(crate::types::image_overflow)?
    };

    header
        .checked_add(entries)
        .ok_or_else(crate::types::image_overflow)
}

fn parent_cluster(tree: &DirIndex<'_>, map: &Map<'_>, dir_index: usize) -> ClusterId {
    let parent = tree.parent_of(dir_index);
    if parent == ROOT_INDEX {
        return ClusterId::new(0);
    }

    map.dir_start(parent).unwrap_or(ROOT_CLUSTER)
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;
    use crate::arena::{ClusterRegions, Scratch};
    use crate::name::alias::assign;

    fn sample<'a, 'w>(
        files: &'a [FileMeta<'a>],
        words: &'w mut [u64],
    ) -> (DirIndex<'w>, Aliases<'w>, Vec<u64>) {
        let split = Scratch::new(words)
            .split(files)
            .expect("the arena must fit");
        let tree = DirIndex::collect(files, split.views);
        let aliases = assign(
            files,
            &tree,
            split.alias_names,
            split.alias_starts,
            split.alias_sorted,
        )
        .expect("aliases must be assigned");
        let sizes = (0..tree.len())
            .map(|dir_index| {
                size_of(&tree, files, &aliases, dir_index).expect("directory size must compute")
            })
            .collect();

        (tree, aliases, sizes)
    }

    fn sample_map<'a>(
        store: &'a mut [u64],
        dir_starts: &[u64],
        dir_counts: &[u64],
        file_starts: &[u64],
        file_counts: &[u64],
    ) -> Map<'a> {
        let dirs = dir_starts.len();
        let files = file_starts.len();
        let (dir_start_region, rest) = store.split_at_mut(dirs);
        let (dir_count_region, rest) = rest.split_at_mut(dirs);
        let (file_start_region, file_count_region) = rest.split_at_mut(files);
        dir_start_region.copy_from_slice(dir_starts);
        dir_count_region.copy_from_slice(dir_counts);
        file_start_region.copy_from_slice(file_starts);
        file_count_region.copy_from_slice(file_counts);

        Map::from_regions(
            ClusterRegions {
                dir_starts: dir_start_region,
                dir_counts: dir_count_region,
                file_starts: file_start_region,
                file_counts: file_count_region,
            },
            dirs,
            files,
        )
    }

    #[test]
    fn sizes_match_the_emitted_bytes() {
        // ARRANGE
        let files = &[
            FileMeta::new("EFI/BOOT/BOOTAA64.EFI", 11),
            FileMeta::new("config.txt", 6),
            FileMeta::new("act-led.dtbo", 2),
        ];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let (tree, aliases, sizes) = sample(files, &mut words);
        let mut store = [0_u64; 12];
        let map = sample_map(&mut store, &[2, 5, 6], &[3, 1, 1], &[7, 8, 9], &[1, 1, 1]);

        // ACT / ASSERT
        for dir_index in 0..tree.len() {
            let mut data = Vec::new();
            let written = emit(
                &mut data,
                files,
                &tree,
                &map,
                &aliases,
                VolumeLabel::DEFAULT,
                dir_index,
            )
            .expect("the directory must emit");
            let expected = *sizes.get(dir_index).unwrap_or(&0);
            assert_eq!(
                u64::try_from(data.len()).unwrap_or(u64::MAX),
                expected,
                "size of {}",
                tree.path(files, dir_index)
            );
            assert_eq!(
                written,
                expected,
                "count of {}",
                tree.path(files, dir_index)
            );
        }
    }

    #[test]
    fn root_carries_the_volume_label() {
        // ARRANGE
        let files = &[FileMeta::new("config.txt", 6)];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let (tree, aliases, sizes) = sample(files, &mut words);
        let mut store = [0_u64; 4];
        let map = sample_map(&mut store, &[2], &[1], &[3], &[1]);
        let label = VolumeLabel::DEFAULT;

        // ACT
        let mut data = Vec::new();
        emit(&mut data, files, &tree, &map, &aliases, label, 0).expect("the root must emit");

        // ASSERT
        assert_eq!(
            data.get(..11),
            Some(&label.as_bytes()[..]),
            "the label entry must come first"
        );
        assert_eq!(
            data.get(11),
            Some(&crate::types::ATTR_VOLUME_ID),
            "label attribute"
        );
        assert_eq!(
            u64::try_from(data.len()).unwrap_or(u64::MAX),
            *sizes.first().unwrap_or(&0)
        );
    }

    #[test]
    fn nested_directories_emit_dot_entries_first() {
        // ARRANGE
        let files = &[FileMeta::new("EFI/BOOT/BOOTAA64.EFI", 11)];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let (tree, aliases, _) = sample(files, &mut words);
        let mut store = [0_u64; 8];
        let map = sample_map(&mut store, &[2, 3, 4], &[1, 1, 1], &[5], &[1]);

        // ACT
        let mut data = Vec::new();
        emit(
            &mut data,
            files,
            &tree,
            &map,
            &aliases,
            VolumeLabel::DEFAULT,
            1,
        )
        .expect("the child must emit");

        // ASSERT
        assert_eq!(data.get(..3), Some(&b".  "[..]), "`.` first");
        assert_eq!(data.get(32..35), Some(&b".. "[..]), "`..` second");
        assert_eq!(
            data.get(64..70),
            Some(&b"BOOT  "[..]),
            "the subdirectory follows"
        );
    }
}
