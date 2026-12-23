//! Btrfs filesystem creation core and std file adapter.

mod accessors;
mod builders;
mod checksum;
mod chunk;
mod context;
mod layout;
mod node;
mod structures;
mod trees;

use context::Mkfs;

use crate::error::{BtrfsError, Result};
use crate::{FormatConfig, WriteAt};

#[cfg(feature = "std")]
impl WriteAt for std::fs::File {
    fn write_at(&mut self, offset: u64, data: &[u8]) -> core::io::Result<()> {
        blockdev::io::write_at(self, offset, data)
    }

    fn sync(&mut self) -> core::io::Result<()> {
        blockdev::io::sync(self)
    }
}

/// Build a complete Btrfs filesystem on `target` without syncing it.
pub(crate) fn build<W: WriteAt>(
    target: &mut W,
    device_size: u64,
    config: &FormatConfig<'_>,
) -> Result<()> {
    let mut ctx = Mkfs::new(target, device_size, config.label, config);

    ctx.make_btrfs()
}

fn write_bytes(
    dest: &mut [u8],
    offset: usize,
    src: &[u8],
    overflow: &'static str,
    too_small: &'static str,
) -> Result<()> {
    byte_access::write::bytes(dest, offset, src)
        .map_err(|error| write_error(error, overflow, too_small))
}

const fn write_error(
    error: byte_access::error::ByteAccessError,
    overflow: &'static str,
    too_small: &'static str,
) -> BtrfsError {
    match error {
        byte_access::error::ByteAccessError::Overflow => BtrfsError::Mkfs(overflow),
        byte_access::error::ByteAccessError::TooSmall { .. }
        | byte_access::error::ByteAccessError::Truncated { .. } => BtrfsError::Mkfs(too_small),
    }
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use super::*;
    use crate::error::BtrfsError;
    use crate::format_with;

    const DEVICE_5G: u64 = 5_368_709_120;

    #[derive(Default)]
    struct Sink {
        writes: usize,
        synced: bool,
    }

    impl WriteAt for Sink {
        fn write_at(&mut self, _offset: u64, _data: &[u8]) -> core::io::Result<()> {
            self.writes = self.writes.saturating_add(1);

            Ok(())
        }

        fn sync(&mut self) -> core::io::Result<()> {
            self.synced = true;

            Ok(())
        }
    }

    struct FailingWriter;

    impl WriteAt for FailingWriter {
        fn write_at(&mut self, _offset: u64, _data: &[u8]) -> core::io::Result<()> {
            Err(core::io::Error::from(core::io::ErrorKind::Other))
        }
    }

    const fn config() -> FormatConfig<'static> {
        FormatConfig {
            label: "test",
            fsid: [1; 16],
            chunk_uuid: [2; 16],
            dev_uuid: [3; 16],
            fs_uuid: [4; 16],
            timestamp: 42,
        }
    }

    #[test]
    fn format_with_writes_and_syncs_target() {
        // ARRANGE
        let mut target = Sink::default();
        let cfg = config();

        // ACT
        let result = format_with(&mut target, DEVICE_5G, &cfg);

        // ASSERT
        assert!(matches!(result, Ok(())), "format_with failed: {result:?}");
        assert!(target.synced, "format_with must sync the target");
        assert!(target.writes > 0, "format_with must write metadata");
    }

    #[test]
    fn format_with_returns_io_error_on_write_failure() {
        // ARRANGE
        let mut target = FailingWriter;
        let cfg = config();

        // ACT
        let result = format_with(&mut target, DEVICE_5G, &cfg);

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::Io(_))));
    }

    #[test]
    fn format_with_rejects_small_device() {
        // ARRANGE
        let mut target = Sink::default();
        let cfg = config();

        // ACT
        let result = format_with(&mut target, 0x0010_0000, &cfg);

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::DeviceTooSmall { .. })));
        assert!(!target.synced, "failed formatting must not sync");
    }
}
