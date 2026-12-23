//! Chunk building utilities for btrfs filesystem creation.
//!
//! This module provides a unified interface for building chunk items,
//! eliminating duplication between SINGLE and DUP chunk creation.

use core::mem::size_of;

use super::accessors::{write_u16, write_u32, write_u64, write_uuid};
use super::layout::{BTRFS_DEFAULT_SECTORSIZE, BTRFS_EXTENT_TREE_OBJECTID, BTRFS_STRIPE_LEN};
use super::structures::{AsBytes as _, BTRFS_UUID_SIZE, BtrfsChunk, BtrfsStripe};
use super::{CopyContext, write_bytes};
use crate::error::{BtrfsError, Result};

// Data block-group profile flag.
pub(super) const BTRFS_BLOCK_GROUP_DATA: u64 = 1 << 0;

// System block-group profile flag.
pub(super) const BTRFS_BLOCK_GROUP_SYSTEM: u64 = 1 << 1;

// Metadata block-group profile flag.
pub(super) const BTRFS_BLOCK_GROUP_METADATA: u64 = 1 << 2;

// DUP block-group profile flag.
pub(super) const BTRFS_BLOCK_GROUP_DUP: u64 = 1 << 5;

// Maximum number of stripes a chunk item can hold.
const MAX_STRIPES: usize = 2;

// Configuration for a single stripe.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct StripeConfig {
    pub devid: u64,
    pub offset: u64,
}

// Builder for btrfs chunk items.
#[derive(Debug)]
pub(super) struct Builder {
    length: u64,
    chunk_type: u64,
    stripes: [StripeConfig; MAX_STRIPES],
    stripe_count: usize,
}

impl Builder {
    // Maximum serialized size of a chunk item with the supported stripes.
    pub(super) const MAX_BYTES: usize =
        size_of::<BtrfsChunk>() + MAX_STRIPES * size_of::<BtrfsStripe>();

    // Create a new chunk builder with the given length.
    #[must_use = "the builder must be used to produce the chunk"]
    pub(super) const fn new(length: u64, chunk_type: u64) -> Self {
        Self {
            length,
            chunk_type,
            stripes: [StripeConfig {
                devid: 0,
                offset: 0,
            }; MAX_STRIPES],
            stripe_count: 0,
        }
    }

    // Create a SINGLE chunk (one stripe).
    #[must_use = "dropping it discards the configured chunk"]
    pub(super) const fn single(length: u64, chunk_type: u64, physical_offset: u64) -> Self {
        Self {
            length,
            chunk_type,
            stripes: [
                StripeConfig {
                    devid: 1,
                    offset: physical_offset,
                },
                StripeConfig {
                    devid: 0,
                    offset: 0,
                },
            ],
            stripe_count: 1,
        }
    }

    // Create a DUP chunk (two stripes on the same device).
    #[must_use = "dropping it discards the configured chunk"]
    pub(super) const fn dup(
        length: u64,
        chunk_type: u64,
        phys_offset_0: u64,
        phys_offset_1: u64,
    ) -> Self {
        Self {
            length,
            chunk_type: chunk_type | BTRFS_BLOCK_GROUP_DUP,
            stripes: [
                StripeConfig {
                    devid: 1,
                    offset: phys_offset_0,
                },
                StripeConfig {
                    devid: 1,
                    offset: phys_offset_1,
                },
            ],
            stripe_count: MAX_STRIPES,
        }
    }

    // Add a stripe to this chunk.
    #[cfg(test)]
    #[cfg(feature = "std")]
    pub(super) fn add_stripe(&mut self, devid: u64, offset: u64) -> Result<()> {
        let next_count = self
            .stripe_count
            .checked_add(1)
            .ok_or(BtrfsError::Mkfs("chunk stripe count overflow"))?;
        let slot = self
            .stripes
            .get_mut(self.stripe_count)
            .ok_or(BtrfsError::Mkfs("too many chunk stripes"))?;
        *slot = StripeConfig { devid, offset };
        self.stripe_count = next_count;

        Ok(())
    }

    // Build the chunk item data into `out` and return its byte length.
    pub(super) fn build_into(
        &self,
        dev_uuid: &[u8; BTRFS_UUID_SIZE],
        out: &mut [u8],
    ) -> Result<usize> {
        let num_stripes = self.stripe_count;
        let stripe_bytes = num_stripes
            .checked_mul(size_of::<BtrfsStripe>())
            .ok_or(BtrfsError::Mkfs("chunk stripe buffer size overflow"))?;
        let buf_size = size_of::<BtrfsChunk>()
            .checked_add(stripe_bytes)
            .ok_or(BtrfsError::Mkfs("chunk buffer size overflow"))?;
        if out.len() < buf_size {
            return Err(BtrfsError::Mkfs("chunk buffer too small"));
        }

        let mut chunk = BtrfsChunk {
            length: [0; 8],
            owner: [0; 8],
            stripe_len: [0; 8],
            type_: [0; 8],
            io_align: [0; 4],
            io_width: [0; 4],
            sector_size: [0; 4],
            num_stripes: [0; 2],
            sub_stripes: [0; 2],
        };
        write_u64(&mut chunk.length, self.length);
        write_u64(&mut chunk.owner, BTRFS_EXTENT_TREE_OBJECTID);
        write_u64(&mut chunk.stripe_len, BTRFS_STRIPE_LEN);
        write_u64(&mut chunk.type_, self.chunk_type);
        write_u32(&mut chunk.io_align, BTRFS_DEFAULT_SECTORSIZE);
        write_u32(&mut chunk.io_width, BTRFS_DEFAULT_SECTORSIZE);
        write_u32(&mut chunk.sector_size, BTRFS_DEFAULT_SECTORSIZE);
        let num_stripes = u16::try_from(num_stripes)
            .map_err(|_error| BtrfsError::Mkfs("too many chunk stripes"))?;
        write_u16(&mut chunk.num_stripes, num_stripes);
        write_u16(&mut chunk.sub_stripes, 0);
        let mut offset = chunk
            .write_to(out)
            .ok_or(BtrfsError::Mkfs("chunk buffer too small"))?;

        for stripe_config in self
            .stripes
            .get(..self.stripe_count)
            .ok_or(BtrfsError::Mkfs("too many chunk stripes"))?
        {
            let mut stripe = BtrfsStripe {
                devid: [0; 8],
                offset: [0; 8],
                dev_uuid: [0; BTRFS_UUID_SIZE],
            };
            write_u64(&mut stripe.devid, stripe_config.devid);
            write_u64(&mut stripe.offset, stripe_config.offset);
            write_uuid(&mut stripe.dev_uuid, dev_uuid);
            let mut stripe_bytes = [0_u8; size_of::<BtrfsStripe>()];
            stripe
                .write_to(&mut stripe_bytes)
                .ok_or(BtrfsError::Mkfs("chunk stripe buffer too small"))?;
            let next_offset = offset
                .checked_add(size_of::<BtrfsStripe>())
                .ok_or(BtrfsError::Mkfs("chunk buffer size overflow"))?;
            write_bytes(
                out,
                offset,
                &stripe_bytes,
                CopyContext {
                    overflow: "chunk buffer size overflow",
                    too_small: "chunk buffer too small",
                },
            )?;
            offset = next_offset;
        }

        Ok(offset)
    }
}

impl Default for Builder {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

#[cfg(test)]
#[cfg(feature = "std")]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    const fn dev_uuid() -> [u8; BTRFS_UUID_SIZE] {
        [
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE,
            0xFF, 0x00,
        ]
    }

    fn build(builder: &Builder) -> Vec<u8> {
        let mut buf = [0_u8; Builder::MAX_BYTES];
        let len = builder.build_into(&dev_uuid(), &mut buf).unwrap();

        buf.get(..len).unwrap().to_vec()
    }

    #[test]
    fn single_chunk_encodes_header_and_one_stripe() {
        // ARRANGE
        let builder = Builder::single(0x0080_0000, BTRFS_BLOCK_GROUP_DATA, 0x2000_0000);

        // ACT
        let bytes = build(&builder);

        // ASSERT
        assert_eq!(bytes.len(), 80);
        assert_eq!(byte_access::read::u64_le(&bytes, 0).unwrap(), 0x0080_0000);
        assert_eq!(
            byte_access::read::u64_le(&bytes, 8).unwrap(),
            BTRFS_EXTENT_TREE_OBJECTID
        );
        assert_eq!(
            byte_access::read::u64_le(&bytes, 16).unwrap(),
            BTRFS_STRIPE_LEN
        );
        assert_eq!(
            byte_access::read::u64_le(&bytes, 24).unwrap(),
            BTRFS_BLOCK_GROUP_DATA
        );
        assert_eq!(
            byte_access::read::u32_le(&bytes, 32).unwrap(),
            BTRFS_DEFAULT_SECTORSIZE
        );
        assert_eq!(
            byte_access::read::u32_le(&bytes, 36).unwrap(),
            BTRFS_DEFAULT_SECTORSIZE
        );
        assert_eq!(
            byte_access::read::u32_le(&bytes, 40).unwrap(),
            BTRFS_DEFAULT_SECTORSIZE
        );
        assert_eq!(byte_access::read::u16_le(&bytes, 44).unwrap(), 1);
        assert_eq!(byte_access::read::u16_le(&bytes, 46).unwrap(), 0);
        assert_eq!(byte_access::read::u64_le(&bytes, 48).unwrap(), 1);
        assert_eq!(byte_access::read::u64_le(&bytes, 56).unwrap(), 0x2000_0000);
        assert_eq!(bytes.get(64..80), Some(dev_uuid().as_slice()));
    }

    #[test]
    fn dup_chunk_sets_flag_and_two_stripes() {
        // ARRANGE
        let builder = Builder::dup(
            0x0080_0000,
            BTRFS_BLOCK_GROUP_SYSTEM,
            0x1000_0000,
            0x1400_0000,
        );

        // ACT
        let bytes = build(&builder);

        // ASSERT
        assert_eq!(bytes.len(), 112);
        assert_eq!(
            byte_access::read::u64_le(&bytes, 24).unwrap(),
            BTRFS_BLOCK_GROUP_SYSTEM | BTRFS_BLOCK_GROUP_DUP
        );
        assert_eq!(byte_access::read::u16_le(&bytes, 44).unwrap(), 2);
        assert_eq!(byte_access::read::u64_le(&bytes, 48).unwrap(), 1);
        assert_eq!(byte_access::read::u64_le(&bytes, 56).unwrap(), 0x1000_0000);
        assert_eq!(byte_access::read::u64_le(&bytes, 80).unwrap(), 1);
        assert_eq!(byte_access::read::u64_le(&bytes, 88).unwrap(), 0x1400_0000);
    }

    #[test]
    fn add_stripe_preserves_insertion_order() {
        // ARRANGE
        let mut builder = Builder::new(1_024, BTRFS_BLOCK_GROUP_METADATA);
        builder.add_stripe(3, 100).unwrap();
        builder.add_stripe(4, 200).unwrap();

        // ACT
        let bytes = build(&builder);

        // ASSERT
        assert_eq!(byte_access::read::u64_le(&bytes, 48).unwrap(), 3);
        assert_eq!(byte_access::read::u64_le(&bytes, 80).unwrap(), 4);
    }

    #[test]
    fn default_builder_serializes_zeroed_chunk() {
        // ARRANGE
        let builder = Builder::default();

        // ACT
        let bytes = build(&builder);

        // ASSERT
        assert_eq!(bytes.len(), 48);
        assert_eq!(byte_access::read::u64_le(&bytes, 0).unwrap(), 0);
        assert_eq!(byte_access::read::u16_le(&bytes, 44).unwrap(), 0);
    }

    #[test]
    fn add_stripe_rejects_more_than_two_stripes() {
        // ARRANGE
        let mut builder = Builder::new(1, 0);
        builder.add_stripe(1, 0).unwrap();
        builder.add_stripe(2, 0).unwrap();

        // ACT
        let result = builder.add_stripe(3, 0);

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::Mkfs(_))));
    }

    #[test]
    fn build_into_rejects_buffer_smaller_than_chunk() {
        // ARRANGE
        let builder = Builder::single(1, 0, 0);
        let mut buf = [0_u8; 79];

        // ACT
        let result = builder.build_into(&dev_uuid(), &mut buf);

        // ASSERT
        assert!(matches!(result, Err(BtrfsError::Mkfs(_))));
    }
}
