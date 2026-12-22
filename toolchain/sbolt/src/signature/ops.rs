//! Signature utilities: `WIN_CERTIFICATE` builder, hashing, arithmetic.

use sha2::{Digest as _, Sha256};

use crate::error::{Result, SboltError};

pub(super) const CERT_TABLE_ENTRY_SIZE: usize = 4;
pub(super) const WIN_CERT_HEADER_SIZE: usize = 8;
const WIN_CERT_REVISION_2_0: u16 = 0x0200;
const WIN_CERT_TYPE_PKCS_SIGNED_DATA: u16 = 0x0002;

/// Build `WIN_CERTIFICATE` for standard Authenticode (type 0x0002).
pub(super) fn build_win_certificate(pkcs7_der: &[u8]) -> Result<Vec<u8>> {
    let total_size = WIN_CERT_HEADER_SIZE
        .checked_add(pkcs7_der.len())
        .ok_or(SboltError::Context("WIN_CERTIFICATE size overflow"))?;
    let total_size_u32 = u32::try_from(total_size)
        .map_err(|_size_error| SboltError::Context("WIN_CERTIFICATE exceeds u32"))?;
    let mut result = Vec::with_capacity(total_size);
    result.extend_from_slice(&total_size_u32.to_le_bytes());
    result.extend_from_slice(&WIN_CERT_REVISION_2_0.to_le_bytes());
    result.extend_from_slice(&WIN_CERT_TYPE_PKCS_SIGNED_DATA.to_le_bytes());
    result.extend_from_slice(pkcs7_der);

    Ok(result)
}

/// Hash a range of data, excluding specified regions.
pub(super) fn hash_range_excluding<const N: usize>(
    ctx: &mut Sha256,
    data: &[u8],
    start: usize,
    end: usize,
    exclusions: &[(usize, usize); N],
) -> Result<()> {
    // (offset, input position, length). The position tiebreaks equal offsets so
    // the ordering matches a stable sort of the input.
    let mut ordered = [(0_usize, 0_usize, 0_usize); N];
    let mut count = 0_usize;
    let in_range = exclusions
        .iter()
        .enumerate()
        .filter(|&(_, &(off, _))| off >= start && off < end);
    for (slot, (index, &(off, len))) in ordered.iter_mut().zip(in_range) {
        *slot = (off, index, len);
        count = count.saturating_add(1);
    }
    let ordered = ordered
        .get_mut(..count)
        .ok_or(SboltError::Context("exclusion count out of bounds"))?;
    ordered.sort_unstable_by_key(|&(off, index, _)| (off, index));

    let mut pos = start;
    for &(excl_off, _, excl_len) in ordered.iter() {
        if pos < excl_off {
            let range_bytes = data
                .get(pos..excl_off)
                .ok_or(SboltError::Context("excluded range exceeds file"))?;
            ctx.update(range_bytes);
        }
        pos = excl_off
            .checked_add(excl_len)
            .ok_or(SboltError::Context("excluded range end overflow"))?;
    }

    if pos < end {
        let range_bytes = data
            .get(pos..end)
            .ok_or(SboltError::Context("hashed range exceeds file"))?;
        ctx.update(range_bytes);
    }

    Ok(())
}

pub(super) fn put_u32_le(data: &mut [u8], offset: usize, value: u32) -> Result<()> {
    let end = offset
        .checked_add(CERT_TABLE_ENTRY_SIZE)
        .ok_or(SboltError::Context("write_u32 range end overflow"))?;
    let bytes = data
        .get_mut(offset..end)
        .ok_or(SboltError::Context("write u32 beyond buffer"))?;
    bytes.copy_from_slice(&value.to_le_bytes());

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashing_skips_exclusions_ordered_by_offset() {
        // ARRANGE
        let data = b"0123456789";
        let mut ctx = Sha256::new();

        // ACT
        hash_range_excluding(&mut ctx, data, 0, data.len(), &[(5, 2), (2, 2)]).expect("hash range");

        // ASSERT
        assert_eq!(ctx.finalize(), Sha256::digest(b"014789"));
    }

    #[test]
    fn hashing_keeps_equal_exclusions_in_input_order() {
        // ARRANGE
        let data = b"0123456789";
        let mut ctx = Sha256::new();

        // ACT
        hash_range_excluding(&mut ctx, data, 0, data.len(), &[(4, 1), (4, 3)]).expect("hash range");

        // ASSERT
        assert_eq!(ctx.finalize(), Sha256::digest(b"0123789"));
    }

    #[test]
    fn hashing_ignores_exclusions_outside_the_range() {
        // ARRANGE
        let data = b"0123456789";
        let mut ctx = Sha256::new();

        // ACT
        hash_range_excluding(&mut ctx, data, 2, 6, &[(0, 2), (8, 2)]).expect("hash range");

        // ASSERT
        assert_eq!(ctx.finalize(), Sha256::digest(b"2345"));
    }
}
