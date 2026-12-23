//! Single-pass directory-tree index for the FAT builder.

mod collect;

use crate::arena::Views;
use crate::types::FileMeta;

/// A directory entry source: a subdirectory or a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Subdirectory, indexed into `Map::dir_start`.
    Directory(usize),
    /// File, indexed into `Map::file_start`.
    File(usize),
}

/// Structural index over the file set.
pub(crate) struct DirIndex<'s> {
    views: Views<'s>,
    len: usize,
}

impl core::fmt::Debug for DirIndex<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let files = self
            .views
            .file_len
            .get(..self.len)
            .unwrap_or(&[])
            .iter()
            .map(|&count| usize::try_from(count).unwrap_or(usize::MAX))
            .sum::<usize>();

        f.debug_struct("DirIndex")
            .field("dirs", &self.len)
            .field("files", &files)
            .finish()
    }
}

impl DirIndex<'_> {
    /// Number of directories in the tree.
    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    /// Directory path by index.
    pub(crate) fn path<'f>(&self, files: &'f [FileMeta<'f>], dir_index: usize) -> &'f str {
        if dir_index >= self.len {
            return "";
        }

        let word = self.views.dir_file.get(dir_index).copied().unwrap_or(0);
        let file_index = collect::unpack_file(word);
        let prefix = collect::unpack_prefix(word);

        files
            .get(file_index)
            .and_then(|file| file.path.get(..prefix))
            .unwrap_or("")
    }

    /// Index of a directory's parent (root maps to itself).
    pub(crate) fn parent_of(&self, dir_index: usize) -> usize {
        word_to_index(self.views.parent.get(dir_index).copied().unwrap_or(0))
    }

    /// File indices belonging to a directory, in input order.
    pub(crate) fn files(&self, dir_index: usize) -> &[u64] {
        Self::range(
            self.views.file_start,
            self.views.file_len,
            self.views.file_owner,
            dir_index,
            self.len,
        )
    }

    /// Subdirectory indices belonging to a directory, in sorted order.
    pub(crate) fn subdirs(&self, dir_index: usize) -> &[u64] {
        Self::range(
            self.views.sub_start,
            self.views.sub_len,
            self.views.sub_owner,
            dir_index,
            self.len,
        )
    }

    /// Entries of a directory in emission order: subdirectories, then files.
    pub(crate) fn entries<'x>(
        &'x self,
        files: &'x [FileMeta<'x>],
        dir_index: usize,
    ) -> impl Iterator<Item = (&'x str, Kind)> + 'x {
        let subdirs = self.subdirs(dir_index).iter().map(move |&child| {
            let child = word_to_index(child);
            (
                Self::name_of(self.path(files, child)),
                Kind::Directory(child),
            )
        });
        let entries = self.files(dir_index).iter().map(move |&index| {
            let index = word_to_index(index);
            let name = files.get(index).map_or("", |file| Self::name_of(file.path));
            (name, Kind::File(index))
        });

        subdirs.chain(entries)
    }

    /// File name component of a path (text after the last separator).
    pub(crate) fn name_of(path: &str) -> &str {
        match path.rfind('/') {
            Some(slash) => slash
                .checked_add(1)
                .and_then(|start| path.get(start..))
                .unwrap_or(""),
            None => path,
        }
    }

    fn parent_path(path: &str) -> &str {
        match path.rfind('/') {
            Some(slash) => path.get(..slash).unwrap_or(""),
            None => "",
        }
    }

    fn range<'v>(
        start: &'v [u64],
        len: &'v [u64],
        owner: &'v [u64],
        dir: usize,
        bound: usize,
    ) -> &'v [u64] {
        if dir >= bound {
            return &[];
        }

        let start = word_to_index(start.get(dir).copied().unwrap_or(0));
        let len = word_to_index(len.get(dir).copied().unwrap_or(0));

        start
            .checked_add(len)
            .and_then(|end| owner.get(start..end))
            .unwrap_or(&[])
    }
}

fn word_to_index(word: u64) -> usize {
    usize::try_from(word).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;
    use crate::arena::Scratch;

    fn index(word: u64) -> usize {
        usize::try_from(word).expect("a directory index must fit a usize")
    }

    fn tree<'w>(files: &[FileMeta<'_>], words: &'w mut [u64]) -> DirIndex<'w> {
        let views = Scratch::new(words)
            .split(files)
            .expect("the arena must fit")
            .views;

        DirIndex::collect(files, views)
    }

    #[test]
    fn collect_dedupes_shared_ancestors() {
        // ARRANGE
        let files = &[
            FileMeta::new("EFI/BOOT/BOOTX64.EFI", 11),
            FileMeta::new("EFI/BOOT/second.efi", 5),
            FileMeta::new("cfg.txt", 6),
        ];
        let mut words = vec![0_u64; Scratch::words_for(files)];

        // ACT
        let tree = tree(files, &mut words);

        // ASSERT
        assert_eq!(tree.len(), 3, "only \"\", \"EFI\" and \"EFI/BOOT\" exist");
        assert_eq!(tree.path(files, 0), "");
        assert_eq!(tree.path(files, 1), "EFI");
        assert_eq!(tree.path(files, 2), "EFI/BOOT");
    }

    #[test]
    fn parent_links_point_at_prefix_directories() {
        // ARRANGE
        let files = &[
            FileMeta::new("EFI/BOOT/BOOTX64.EFI", 11),
            FileMeta::new("cfg.txt", 6),
        ];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let tree = tree(files, &mut words);

        // ACT
        let boot_parent = tree.parent_of(2);
        let efi_parent = tree.parent_of(1);
        let root_parent = tree.parent_of(0);

        // ASSERT
        assert_eq!(tree.path(files, boot_parent), "EFI");
        assert_eq!(tree.path(files, efi_parent), "");
        assert_eq!(root_parent, 0, "root maps to itself");
    }

    #[test]
    fn children_are_grouped_by_parent_directory() {
        // ARRANGE
        let files = &[
            FileMeta::new("EFI/BOOT/BOOTX64.EFI", 11),
            FileMeta::new("cfg.txt", 6),
            FileMeta::new("EFI/version", 2),
        ];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let tree = tree(files, &mut words);

        // ACT
        let boot_dir = tree.subdirs(1).first().copied().map_or(0, index);

        // ASSERT
        assert_eq!(tree.files(boot_dir), &[0], "BOOTX64.EFI lives in EFI/BOOT");
        assert_eq!(tree.files(0), &[1], "cfg.txt lives in root");
        assert_eq!(tree.files(1), &[2], "version lives in EFI");
    }

    #[test]
    fn subdirs_are_emitted_in_sorted_order() {
        // ARRANGE
        let files = &[FileMeta::new("b/one", 1), FileMeta::new("a/two", 1)];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let tree = tree(files, &mut words);

        // ACT
        let subdirs = tree.subdirs(0);

        // ASSERT
        assert_eq!(
            tree.path(files, subdirs.first().copied().map_or(0, index)),
            "a"
        );
        assert_eq!(
            tree.path(files, subdirs.get(1).copied().map_or(0, index)),
            "b"
        );
    }

    #[test]
    fn subdirs_are_ordered_by_length_then_bytes() {
        // ARRANGE
        let files = &[FileMeta::new("aa/y", 1), FileMeta::new("b/x", 1)];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let tree = tree(files, &mut words);

        // ACT
        let subdirs: Vec<&str> = tree
            .subdirs(0)
            .iter()
            .map(|&dir| tree.path(files, index(dir)))
            .collect();

        // ASSERT
        assert_eq!(
            subdirs,
            vec!["b", "aa"],
            "\"b\" (len 1) must come before \"aa\" (len 2), which is not lexicographic order"
        );
    }

    #[test]
    fn collect_sorts_and_compacts_scattered_ancestors() {
        // ARRANGE
        let files = &[
            FileMeta::new("m/n/o/p/f1", 1),
            FileMeta::new("a/b/m/n/f2", 1),
            FileMeta::new("z/m/n/o/p/f3", 1),
            FileMeta::new("m/n/o/q/f4", 1),
        ];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let tree = tree(files, &mut words);

        // ACT
        let paths: Vec<&str> = (0..tree.len())
            .map(|index| tree.path(files, index))
            .collect();

        // ASSERT
        assert_eq!(
            paths,
            vec![
                "",
                "a",
                "m",
                "z",
                "a/b",
                "m/n",
                "z/m",
                "a/b/m",
                "m/n/o",
                "z/m/n",
                "a/b/m/n",
                "m/n/o/p",
                "m/n/o/q",
                "z/m/n/o",
                "z/m/n/o/p",
            ],
            "directories must be ordered by length then bytes, with duplicates removed"
        );
    }

    #[test]
    fn entries_are_emitted_directories_first_then_files() {
        // ARRANGE
        let files = &[
            FileMeta::new("zeta.txt", 1),
            FileMeta::new("EFI/BOOT/BOOTX64.EFI", 11),
            FileMeta::new("alpha.txt", 2),
        ];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let tree = tree(files, &mut words);

        // ACT
        let entries: Vec<(&str, Kind)> = tree.entries(files, 0).collect();

        // ASSERT
        assert_eq!(
            entries,
            vec![
                ("EFI", Kind::Directory(1)),
                ("zeta.txt", Kind::File(0)),
                ("alpha.txt", Kind::File(2)),
            ],
            "subdirectories come first, then files in input order"
        );
    }

    #[test]
    fn entries_expose_the_matching_cluster_map_index() {
        // ARRANGE
        let files = &[
            FileMeta::new("EFI/BOOT/BOOTX64.EFI", 11),
            FileMeta::new("overlays/act-led.dtbo", 2),
        ];
        let mut words = vec![0_u64; Scratch::words_for(files)];
        let tree = tree(files, &mut words);

        // ACT
        let entries: Vec<(&str, Kind)> = tree.entries(files, 1).collect();

        // ASSERT
        assert_eq!(
            entries,
            vec![("BOOT", Kind::Directory(2))],
            "EFI only holds the BOOT subdirectory"
        );
        assert_eq!(
            tree.entries(files, 2).next(),
            Some(("BOOTX64.EFI", Kind::File(0)))
        );
    }
}
