//! Materializing streamed image entries into a directory tree.

use std::fs;
use std::os::unix::fs as unix_fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use rustix::fs::{AtFlags, CWD, Gid, Timespec, Timestamps, Uid};

use super::entries::{FileEntry, Kind, Meta};
use crate::error::{KociError, Result};

/// Materializes streamed entries under one root, applying directory metadata last.
///
/// Directory modes and mtimes must land after their children are written, so
/// [`Tree::write`] records them and [`Tree::finish`] replays them deepest first.
pub struct Tree<'a> {
    root: &'a Path,
    dirs: Vec<(String, Meta)>,
}

impl<'a> Tree<'a> {
    /// Create an empty tree rooted at `root`.
    #[must_use = "the tree applies the recorded directory metadata in finish"]
    pub const fn new(root: &'a Path) -> Self {
        Self {
            root,
            dirs: Vec::new(),
        }
    }

    /// Write one streamed entry under the root, replacing any previous path.
    ///
    /// # Errors
    ///
    /// Returns an error when a parent directory or link cannot be created, the
    /// streamed bytes cannot be copied, or metadata cannot be applied.
    pub fn write(&mut self, mut entry: FileEntry<'_>) -> Result<()> {
        let path = self.root.join(&entry.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        match entry.kind {
            Kind::Dir => self.write_dir(entry, &path),
            Kind::File => {
                remove_existing(&path)?;
                write_file(&mut entry, &path)
            }
            Kind::Symlink => {
                remove_existing(&path)?;
                write_symlink(&entry, &path)
            }
            Kind::HardLink => {
                remove_existing(&path)?;
                write_hard_link(&entry, self.root, &path)
            }
        }
    }

    /// Apply the recorded directory metadata, deepest directories first.
    ///
    /// # Errors
    ///
    /// Returns an error when metadata cannot be applied to an existing directory.
    pub fn finish(self) -> Result<()> {
        let mut dirs = self.dirs;
        dirs.sort_by(|left, right| {
            let left = Path::new(&left.0).components().count();
            let right = Path::new(&right.0).components().count();
            right.cmp(&left)
        });

        for (path, meta) in dirs {
            apply_dir_meta(self.root, &path, &meta)?;
        }

        Ok(())
    }

    fn write_dir(&mut self, entry: FileEntry<'_>, path: &Path) -> Result<()> {
        if entry.path.is_empty() {
            return Ok(());
        }
        if !is_directory(path) {
            remove_existing(path)?;
            fs::create_dir_all(path)?;
        }
        self.dirs.push((entry.path, entry.meta));

        Ok(())
    }
}

fn write_file(entry: &mut FileEntry<'_>, path: &Path) -> Result<()> {
    let mut file = fs::File::create_new(path)?;
    std::io::copy(&mut entry.reader, &mut file)?;

    apply_meta(path, &entry.meta, AtFlags::empty())
}

fn write_symlink(entry: &FileEntry<'_>, path: &Path) -> Result<()> {
    let target = entry
        .link
        .as_deref()
        .ok_or_else(|| missing_link(&entry.path))?;
    unix_fs::symlink(target, path)?;

    apply_meta(path, &entry.meta, AtFlags::SYMLINK_NOFOLLOW)
}

fn write_hard_link(entry: &FileEntry<'_>, root: &Path, path: &Path) -> Result<()> {
    let target = entry
        .link
        .as_deref()
        .ok_or_else(|| missing_link(&entry.path))?;
    fs::hard_link(root.join(target), path)?;

    Ok(())
}

fn apply_meta(path: &Path, meta: &Meta, flags: AtFlags) -> Result<()> {
    set_owner(path, meta, flags)?;
    if flags.is_empty() {
        fs::set_permissions(path, fs::Permissions::from_mode(meta.mode & 0o7777))?;
    }

    set_times(path, meta.mtime, flags)
}

fn set_owner(path: &Path, meta: &Meta, flags: AtFlags) -> Result<()> {
    let owner = Some(Uid::from_raw(meta.uid));
    let group = Some(Gid::from_raw(meta.gid));
    match rustix::fs::chownat(CWD, path, owner, group, flags) {
        Ok(()) | Err(rustix::io::Errno::PERM) => Ok(()),
        Err(error) => Err(KociError::IoError(error.into())),
    }
}

fn set_times(path: &Path, mtime: u64, flags: AtFlags) -> Result<()> {
    let time = Timespec {
        tv_sec: i64::try_from(mtime).unwrap_or(i64::MAX),
        tv_nsec: 0,
    };
    let times = Timestamps {
        last_access: time,
        last_modification: time,
    };

    rustix::fs::utimensat(CWD, path, &times, flags)
        .map_err(|error| KociError::IoError(error.into()))
}

fn apply_dir_meta(root: &Path, path: &str, meta: &Meta) -> Result<()> {
    let path = root.join(path);
    if is_directory(&path) {
        apply_meta(&path, meta, AtFlags::empty())?;
    }

    Ok(())
}

fn is_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

fn remove_existing(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path).map_err(KociError::IoError),
        Ok(_) => fs::remove_file(path).map_err(KociError::IoError),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(KociError::IoError(error)),
    }
}

fn missing_link(path: &str) -> KociError {
    KociError::LayerExtractionError(format!("Link entry without a target: {path}"))
}

#[cfg(test)]
mod tests {
    use core::time::Duration;
    use std::io::Cursor;
    use std::os::unix::fs::MetadataExt as _;
    use std::time::UNIX_EPOCH;

    use tempfile::TempDir;

    use super::*;

    fn file_meta() -> Meta {
        Meta {
            mode: 0o644,
            ..Meta::default()
        }
    }

    fn entry<'a>(
        path: &str,
        kind: Kind,
        link: Option<&str>,
        meta: Meta,
        reader: &'a mut dyn std::io::Read,
    ) -> FileEntry<'a> {
        FileEntry {
            path: path.to_owned(),
            kind,
            size: 0,
            link: link.map(str::to_owned),
            meta,
            reader,
        }
    }

    #[test]
    fn write_creates_nested_files_with_mode_and_mtime() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        let meta = Meta {
            mode: 0o640,
            uid: 0,
            gid: 0,
            mtime: 1_700_000_000,
        };
        let mut reader = Cursor::new(b"payload".to_vec());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry("etc/motd", Kind::File, None, meta, &mut reader))
            .expect("write file");
        tree.finish().expect("finish tree");

        // ASSERT
        let path = root.path().join("etc/motd");
        assert_eq!(fs::read(&path).expect("read file"), b"payload");
        let written = fs::metadata(&path).expect("stat file");
        assert_eq!(written.permissions().mode() & 0o7777, 0o640);
        let elapsed = written
            .modified()
            .expect("mtime")
            .duration_since(UNIX_EPOCH)
            .expect("mtime after epoch");
        assert_eq!(elapsed, Duration::from_secs(1_700_000_000));
    }

    #[test]
    fn write_replaces_a_previous_symlink_with_a_file() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        fs::write(root.path().join("real"), b"real").expect("seed target");
        unix_fs::symlink("real", root.path().join("link")).expect("seed symlink");
        let mut reader = Cursor::new(b"replaced".to_vec());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry("link", Kind::File, None, file_meta(), &mut reader))
            .expect("write file");
        tree.finish().expect("finish tree");

        // ASSERT
        assert_eq!(
            fs::read(root.path().join("link")).expect("read file"),
            b"replaced"
        );
        assert_eq!(
            fs::read(root.path().join("real")).expect("read target"),
            b"real"
        );
    }

    #[test]
    fn write_creates_symlinks_with_their_target() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        let mut reader = Cursor::new(Vec::new());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry(
            "etc/resolv.conf",
            Kind::Symlink,
            Some("/run/resolv.conf"),
            Meta::default(),
            &mut reader,
        ))
        .expect("write symlink");
        tree.finish().expect("finish tree");

        // ASSERT
        let target = fs::read_link(root.path().join("etc/resolv.conf")).expect("read link");
        assert_eq!(target, Path::new("/run/resolv.conf"));
    }

    #[test]
    fn write_creates_hard_links_to_extracted_targets() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        let mut reader = Cursor::new(b"shared".to_vec());
        let mut tree = Tree::new(root.path());
        tree.write(entry(
            "etc/motd",
            Kind::File,
            None,
            file_meta(),
            &mut reader,
        ))
        .expect("write target");
        let mut link_reader = Cursor::new(Vec::new());

        // ACT
        tree.write(entry(
            "etc/motd-link",
            Kind::HardLink,
            Some("etc/motd"),
            Meta::default(),
            &mut link_reader,
        ))
        .expect("write hard link");
        tree.finish().expect("finish tree");

        // ASSERT
        let target = fs::metadata(root.path().join("etc/motd")).expect("stat target");
        let link = fs::metadata(root.path().join("etc/motd-link")).expect("stat link");
        assert_eq!(link.ino(), target.ino());
    }

    #[test]
    fn write_reports_links_without_targets() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        let mut reader = Cursor::new(Vec::new());
        let mut tree = Tree::new(root.path());

        // ACT
        let error = tree
            .write(entry(
                "link",
                Kind::Symlink,
                None,
                Meta::default(),
                &mut reader,
            ))
            .expect_err("missing target must fail");

        // ASSERT
        assert!(error.to_string().contains("without a target"));
    }

    #[test]
    fn finish_preserves_the_sticky_bit() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        let mut reader = Cursor::new(Vec::new());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry(
            "tmp",
            Kind::Dir,
            None,
            Meta {
                mode: 0o1777,
                ..Meta::default()
            },
            &mut reader,
        ))
        .expect("write dir");
        tree.finish().expect("finish tree");

        // ASSERT
        let mode = fs::metadata(root.path().join("tmp"))
            .expect("stat dir")
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o1777);
    }

    #[test]
    fn finish_lets_a_read_only_directory_keep_its_child() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        let mut dir_reader = Cursor::new(Vec::new());
        let mut child_reader = Cursor::new(b"child".to_vec());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry(
            "locked",
            Kind::Dir,
            None,
            Meta {
                mode: 0o500,
                ..Meta::default()
            },
            &mut dir_reader,
        ))
        .expect("write dir");
        tree.write(entry(
            "locked/child",
            Kind::File,
            None,
            file_meta(),
            &mut child_reader,
        ))
        .expect("write child");
        tree.finish().expect("finish tree");

        // ASSERT
        let child = root.path().join("locked/child");
        assert_eq!(fs::read(&child).expect("read child"), b"child");
        let mode = fs::metadata(root.path().join("locked"))
            .expect("stat dir")
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o500);
    }

    #[test]
    fn write_replaces_a_file_with_a_directory() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        fs::write(root.path().join("slot"), b"old").expect("seed file");
        let mut reader = Cursor::new(Vec::new());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry(
            "slot",
            Kind::Dir,
            None,
            Meta {
                mode: 0o755,
                ..Meta::default()
            },
            &mut reader,
        ))
        .expect("write dir");
        tree.finish().expect("finish tree");

        // ASSERT
        assert!(
            fs::symlink_metadata(root.path().join("slot"))
                .expect("stat slot")
                .is_dir()
        );
    }

    #[test]
    fn finish_lets_the_upper_layer_win_directory_metadata() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        let mut lower_reader = Cursor::new(Vec::new());
        let mut upper_reader = Cursor::new(Vec::new());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry(
            "etc",
            Kind::Dir,
            None,
            Meta {
                mode: 0o700,
                ..Meta::default()
            },
            &mut lower_reader,
        ))
        .expect("write lower dir");
        tree.write(entry(
            "etc",
            Kind::Dir,
            None,
            Meta {
                mode: 0o755,
                ..Meta::default()
            },
            &mut upper_reader,
        ))
        .expect("write upper dir");
        tree.finish().expect("finish tree");

        // ASSERT
        let mode = fs::metadata(root.path().join("etc"))
            .expect("stat dir")
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o755);
    }

    #[test]
    fn write_keeps_an_existing_directory_with_its_children() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        fs::create_dir_all(root.path().join("var")).expect("seed dir");
        fs::write(root.path().join("var/keep"), b"keep").expect("seed child");
        let mut reader = Cursor::new(Vec::new());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry(
            "var",
            Kind::Dir,
            None,
            Meta {
                mode: 0o755,
                ..Meta::default()
            },
            &mut reader,
        ))
        .expect("write dir");
        tree.finish().expect("finish tree");

        // ASSERT
        assert_eq!(
            fs::read(root.path().join("var/keep")).expect("read child"),
            b"keep"
        );
    }

    #[test]
    fn finish_skips_a_directory_replaced_by_a_file() {
        // ARRANGE
        let root = TempDir::new().expect("temp dir");
        let mut dir_reader = Cursor::new(Vec::new());
        let mut file_reader = Cursor::new(b"file".to_vec());
        let mut tree = Tree::new(root.path());

        // ACT
        tree.write(entry(
            "slot",
            Kind::Dir,
            None,
            Meta {
                mode: 0o500,
                ..Meta::default()
            },
            &mut dir_reader,
        ))
        .expect("write dir");
        tree.write(entry(
            "slot",
            Kind::File,
            None,
            file_meta(),
            &mut file_reader,
        ))
        .expect("write file");
        tree.finish().expect("finish tree");

        // ASSERT
        let slot = root.path().join("slot");
        assert!(fs::symlink_metadata(&slot).expect("stat slot").is_file());
        assert_eq!(fs::read(&slot).expect("read slot"), b"file");
    }
}
