//! Buffered output helpers: fixed sector buffer, buffered sink, zero fill.

use core::io::Write;

use crate::error::Result;

/// Bytes buffered before a write reaches the sink.
pub(crate) const BYTES: usize = 512;

/// Buffers small writes into whole sectors and tracks the byte count.
pub(crate) struct Sink<'w, W: Write> {
    writer: &'w mut W,
    sector: [u8; BYTES],
    len: usize,
    written: u64,
}

impl<'w, W: Write> Sink<'w, W> {
    /// Creates an empty sink around `writer`.
    pub(crate) const fn new(writer: &'w mut W) -> Self {
        Self {
            writer,
            sector: [0_u8; BYTES],
            len: 0,
            written: 0,
        }
    }

    /// Buffers `bytes`, flushing whole sectors as they fill.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<()> {
        let mut rest = bytes;
        while !rest.is_empty() {
            self.flush_full()?;
            rest = self.fill(rest)?;
        }

        Ok(())
    }

    /// Buffers `count` zero bytes, flushing whole sectors as they fill.
    pub(crate) fn push_zeroes(&mut self, count: u64) -> Result<()> {
        let mut rem = count;
        while rem > 0 {
            self.flush_full()?;
            let room = u64::try_from(BYTES.saturating_sub(self.len)).unwrap_or(0);
            let chunk = rem.min(room);
            let take = usize::try_from(chunk).unwrap_or(0);
            byte_access::write::fill(&mut self.sector, self.len, take, 0)?;
            self.len = self.len.saturating_add(take);
            rem = rem
                .checked_sub(chunk)
                .ok_or_else(crate::types::image_overflow)?;
        }

        Ok(())
    }

    /// Flushes the remainder and returns the total bytes written.
    pub(crate) fn finish(mut self) -> Result<u64> {
        self.flush()?;

        Ok(self.written)
    }

    fn flush_full(&mut self) -> Result<()> {
        if self.len == BYTES {
            self.flush()?;
        }

        Ok(())
    }

    fn fill<'b>(&mut self, bytes: &'b [u8]) -> Result<&'b [u8]> {
        let Some(room) = BYTES.checked_sub(self.len) else {
            return Ok(bytes);
        };
        let take = bytes.len().min(room);
        let (chunk, tail) = bytes.split_at(take);
        byte_access::write::bytes(&mut self.sector, self.len, chunk)?;
        self.len = self.len.saturating_add(take);

        Ok(tail)
    }

    fn flush(&mut self) -> Result<()> {
        if self.len == 0 {
            return Ok(());
        }
        self.writer
            .write_all(self.sector.get(..self.len).unwrap_or(&[]))?;
        let written =
            u64::try_from(self.len).map_err(|_conversion_error| crate::types::image_overflow())?;
        self.written = self
            .written
            .checked_add(written)
            .ok_or_else(crate::types::image_overflow)?;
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
        rem = rem
            .checked_sub(chunk)
            .ok_or_else(crate::types::image_overflow)?;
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
        let expected =
            u64::try_from(pushes.checked_mul(chunk.len()).expect("size must fit")).unwrap_or(0);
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
        let payload = [0xAB_u8; BYTES];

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
        let payload = [0xAB_u8; 2 * BYTES];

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

    #[test]
    fn push_zeroes_spans_a_sector_boundary() {
        // ARRANGE
        let mut out = Vec::new();
        let mut sink = Sink::new(&mut out);
        let prefix = [0x5A_u8; 4];
        let zeros = u64::try_from(BYTES)
            .expect("sector size fits u64")
            .saturating_add(8);

        // ACT
        sink.push(&prefix).expect("push must succeed");
        sink.push_zeroes(zeros).expect("zero fill must succeed");
        let written = sink.finish().expect("finish must succeed");

        // ASSERT
        let expected_len = usize::try_from(zeros)
            .expect("zero count fits usize")
            .saturating_add(prefix.len());
        assert_eq!(
            usize::try_from(written).unwrap_or(0),
            expected_len,
            "reported total"
        );
        assert_eq!(out.len(), expected_len, "bytes reached the sink");
        assert_eq!(
            out.get(..prefix.len()),
            Some(prefix.as_slice()),
            "prefix preserved"
        );
        assert!(
            out.get(prefix.len()..)
                .unwrap_or(&[])
                .iter()
                .all(|&byte| byte == 0),
            "remaining bytes zeroed"
        );
    }
}
