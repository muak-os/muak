// Reflected CRC32C (Castagnoli) polynomial.
const CRC32C_POLYNOMIAL: u32 = 0x82F6_3B78;

// Append `data` to a running CRC32C checksum.
pub(super) fn crc32c_append(crc: u32, data: &[u8]) -> u32 {
    let mut state = !crc;
    for &byte in data {
        state ^= u32::from(byte);
        for _ in 0_u32..8_u32 {
            let mask = 0_u32.wrapping_sub(state & 1_u32);
            state = (state >> 1_u32) ^ (CRC32C_POLYNOMIAL & mask);
        }
    }
    !state
}

// Compute Btrfs name hash matching the kernel's `btrfs_name_hash()`.
pub(super) fn btrfs_name_hash(name: &[u8]) -> u64 {
    u64::from(crc32c_append(1, name) ^ 0xFFFF_FFFF)
}

// Compute checksum and write to buffer as little-endian.
pub(super) fn compute_checksum(data: &[u8]) -> [u8; 4] {
    crc32c_append(0, data).to_le_bytes()
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use super::*;

    #[test]
    fn btrfs_name_hash_default() {
        // ARRANGE
        let name = b"default";

        // ACT
        let hash = btrfs_name_hash(name);

        // ASSERT
        assert_eq!(hash, 0x8dbf_c2d2);
    }

    #[test]
    fn btrfs_name_hash_of_empty_name_is_complement_of_seed() {
        // ARRANGE
        let name: &[u8] = b"";

        // ACT
        let hash = btrfs_name_hash(name);

        // ASSERT
        assert_eq!(hash, 0xFFFF_FFFE);
    }

    #[test]
    fn compute_checksum_matches_crc32c_reference_vector() {
        // ARRANGE
        let data = b"123456789";

        // ACT
        let checksum = compute_checksum(data);

        // ASSERT
        assert_eq!(checksum, [0x83, 0x92, 0x06, 0xE3]);
    }

    #[test]
    fn compute_checksum_of_empty_input_is_zero() {
        // ARRANGE
        let data: &[u8] = b"";

        // ACT
        let checksum = compute_checksum(data);

        // ASSERT
        assert_eq!(checksum, [0, 0, 0, 0]);
    }
}
