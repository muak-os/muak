//! xattr-based use counts for koci pull cache entries.

use core::sync::atomic::{AtomicU8, Ordering};
use std::path::Path;
use std::time::SystemTime;

use rustix::fs::XattrFlags;
use rustix::io::Errno;

const USE_COUNT_XATTR: &str = "user.muak.use_count";

const XATTR_UNKNOWN: u8 = 0;
const XATTR_SUPPORTED: u8 = 1;
const XATTR_UNSUPPORTED: u8 = 2;

static XATTR_STATE: AtomicU8 = AtomicU8::new(XATTR_UNKNOWN);

/// The recorded use count of a cache entry, or `0` when it carries none.
pub(crate) fn use_count(path: &Path) -> u64 {
    if unsupported() {
        return 0;
    }

    let mut value = [0_u8; 8];
    let len = match rustix::fs::getxattr(path, USE_COUNT_XATTR, &mut value[..]) {
        Ok(len) => {
            XATTR_STATE.store(XATTR_SUPPORTED, Ordering::Relaxed);
            len
        }
        Err(errno) => {
            record(errno);
            return 0;
        }
    };

    match value
        .get(..len)
        .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
    {
        Some(bytes) => u64::from_le_bytes(bytes),
        None => 0,
    }
}

/// Increment the recorded use count of a cache entry.
pub(crate) fn bump_use_count(path: &Path) {
    if unsupported() {
        return;
    }

    let count = use_count(path).saturating_add(1);
    if unsupported() {
        return;
    }

    match rustix::fs::setxattr(
        path,
        USE_COUNT_XATTR,
        &count.to_le_bytes(),
        XattrFlags::empty(),
    ) {
        Ok(()) => XATTR_STATE.store(XATTR_SUPPORTED, Ordering::Relaxed),
        Err(errno) => record(errno),
    }
}

/// Refresh the mtime and the use count of a cache entry after a use.
pub(crate) fn touch(path: &Path) {
    bump_use_count(path);
    let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) else {
        return;
    };

    drop(file.set_modified(SystemTime::now()));
}

fn unsupported() -> bool {
    XATTR_STATE.load(Ordering::Relaxed) == XATTR_UNSUPPORTED
}

const fn classify(errno: Errno) -> Option<u8> {
    match errno {
        Errno::NODATA => Some(XATTR_SUPPORTED),
        Errno::NOTSUP => Some(XATTR_UNSUPPORTED),
        _ => None,
    }
}

fn record(errno: Errno) {
    if let Some(state) = classify(errno) {
        XATTR_STATE.store(state, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use rustix::io::Errno;
    use tempfile::TempDir;

    use super::{XATTR_SUPPORTED, XATTR_UNSUPPORTED, classify, touch, use_count};

    #[test]
    fn classify_missing_attribute() {
        // ARRANGE
        let errno = Errno::NODATA;

        // ACT
        let outcome = classify(errno);

        // ASSERT
        assert_eq!(outcome, Some(XATTR_SUPPORTED));
    }

    #[test]
    fn classify_unsupported_attribute() {
        // ARRANGE
        let errno = Errno::NOTSUP;

        // ACT
        let outcome = classify(errno);

        // ASSERT
        assert_eq!(outcome, Some(XATTR_UNSUPPORTED));
    }

    #[test]
    fn use_count_without_xattr_is_zero() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("entry");
        std::fs::write(&path, b"data").expect("write entry");

        // ACT
        let count = use_count(&path);

        // ASSERT
        assert_eq!(count, 0, "an entry without the xattr has no recorded count");
    }

    #[test]
    fn touch_refreshes_mtime_and_bumps_the_use_count() {
        // ARRANGE
        let tmp = TempDir::new().expect("temp dir");
        let path = tmp.path().join("entry");
        std::fs::write(&path, b"data").expect("write entry");
        let old = SystemTime::now()
            .checked_sub(core::time::Duration::from_hours(2))
            .expect("old timestamp");
        let file = std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open entry");
        file.set_modified(old).expect("set mtime");
        drop(file);

        // ACT
        touch(&path);
        let count = use_count(&path);
        touch(&path);

        // ASSERT
        let modified = std::fs::metadata(&path)
            .expect("entry meta")
            .modified()
            .expect("entry mtime");
        assert!(modified > old, "touch must refresh the entry mtime");
        assert_eq!(
            use_count(&path),
            count.saturating_add(1),
            "every touch must bump the use count"
        );
    }
}
