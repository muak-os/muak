//! Buffered output helpers: fixed sector buffer, buffered sink, zero fill.

use core::io::Write;

use crate::error::Result;

/// Bytes buffered before a write reaches the sink.
pub(crate) const SECTOR_BYTES: usize = 512;

/// Buffers small writes into whole sectors and tracks the byte count.
pub(crate) struct Sink<'w, W: Write> {
    writer: &'w mut W,
    sector: [u8; SECTOR_BYTES],
    len: usize,
    written: u64,
}

impl<'w, W: Write> Sink<'w, W> {
    /// Creates an empty sink around `writer`.
    pub(crate) const fn new(writer: &'w mut W) -> Self {
        Self {
            writer,
            sector: [0_u8; SECTOR_BYTES],
            len: 0,
            written: 0,
        }
    }

    /// Buffers `bytes`, flushing whole sectors as they fill.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<()> {
        let mut rest = bytes;
        while !rest.is_empty() {
            self.flush_full()?;
            rest = self.fill(rest);
        }

        Ok(())
    }

    /// Flushes the remainder and returns the total bytes written.
    pub(crate) fn finish(mut self) -> Result<u64> {
        self.flush()?;

        Ok(self.written)
    }

    fn flush_full(&mut self) -> Result<()> {
        if self.len == SECTOR_BYTES {
            self.flush()?;
        }

        Ok(())
    }

    fn fill<'b>(&mut self, bytes: &'b [u8]) -> &'b [u8] {
        let room = SECTOR_BYTES.saturating_sub(self.len);
        let take = bytes.len().min(room);
        let (chunk, tail) = bytes.split_at(take);
        let end = self.len.saturating_add(take);
        if let Some(slot) = self.sector.get_mut(self.len..end) {
            slot.copy_from_slice(chunk);
        }
        self.len = end;

        tail
    }

    fn flush(&mut self) -> Result<()> {
        if self.len == 0 {
            return Ok(());
        }
        self.writer
            .write_all(self.sector.get(..self.len).unwrap_or(&[]))?;
        self.written = self
            .written
            .wrapping_add(u64::try_from(self.len).unwrap_or(u64::MAX));
        self.len = 0;

        Ok(())
    }
}

/// Writes `count` zero bytes to `writer`.
pub(crate) fn write_zeros<W: Write>(writer: &mut W, count: u64) -> Result<()> {
    const ZERO_BUF: [u8; 8192] = [0_u8; 8192];
    let buf_len = u64::try_from(ZERO_BUF.len()).unwrap_or(u64::MAX);
    let mut rem = count;
    while rem > 0 {
        let chunk = rem.min(buf_len);
        let n = usize::try_from(chunk).unwrap_or(ZERO_BUF.len());
        writer.write_all(ZERO_BUF.get(..n).unwrap_or(&[]))?;
        rem = rem.saturating_sub(chunk);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn sink_flushes_across_the_sector_boundary() {
        // ARRANGE
        let mut out = Vec::new();
        let mut sink = Sink::new(&mut out);
        let chunk = [0xAB_u8; 4];
        let pushes = 130_usize;

        // ACT
        for _ in 0..pushes {
            sink.push(&chunk).expect("push must succeed");
        }
        let written = sink.finish().expect("finish must succeed");

        // ASSERT
        let expected = u64::try_from(pushes.saturating_mul(chunk.len())).unwrap_or(0);
        assert_eq!(written, expected, "reported total");
        assert_eq!(
            u64::try_from(out.len()).unwrap_or(0),
            expected,
            "bytes reached the sink"
        );
        assert!(
            out.iter().all(|&byte| byte == 0xAB),
            "payload must keep its order"
        );
    }

    #[test]
    fn push_accepts_a_whole_sector() {
        // ARRANGE
        let mut out = Vec::new();
        let mut sink = Sink::new(&mut out);
        let payload = [0xAB_u8; SECTOR_BYTES];

        // ACT
        sink.push(&payload).expect("push must succeed");
        let written = sink.finish().expect("finish must succeed");

        // ASSERT
        assert_eq!(written, 512, "reported total");
        assert_eq!(out.len(), 512, "bytes reached the sink");
    }

    #[test]
    fn push_splits_oversized_writes_across_sectors() {
        // ARRANGE
        let mut out = Vec::new();
        let mut sink = Sink::new(&mut out);
        let payload = [0xAB_u8; 2 * SECTOR_BYTES];

        // ACT
        sink.push(&payload).expect("push must succeed");
        let written = sink.finish().expect("finish must succeed");

        // ASSERT
        assert_eq!(written, 1024, "reported total");
        assert_eq!(
            out.as_slice(),
            payload.as_slice(),
            "payload reached the sink"
        );
    }
}
