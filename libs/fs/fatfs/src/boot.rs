//! FAT32 boot sector and `FSInfo` encoding.

use crate::error::Result;
use crate::types::{
    BACKUP_BOOT_SECTOR, FAT_COUNT, FSINFO_SECTOR, FatLayout, FsInfo, ROOT_CLUSTER, SECTOR_SIZE,
    VOLUME_ID, VolumeLabel, image_overflow,
};

// Bytes in one sector.
const SECTOR_BYTES: usize = 512;
// Bytes per track reported in the BPB.
const SECTORS_PER_TRACK: u16 = 32;
// Heads reported in the BPB.
const HEADS: u16 = 64;
// Hard disk media descriptor.
const MEDIA: u8 = 0xF8;
// BIOS drive number reported in the BPB.
const DRIVE_NUMBER: u8 = 0x80;
// Extended boot signature announcing the FAT32 fields.
const EXTENDED_SIGNATURE: u8 = 0x29;
// `FSInfo` lead signature.
const FSINFO_LEAD: u32 = 0x4161_5252;
// `FSInfo` structure signature.
const FSINFO_STRUCT: u32 = 0x6141_7272;
// `FSInfo` trail signature, including the boot sector signature.
const FSINFO_TRAIL: u32 = 0xAA55_0000;
// Boot code printed when the volume is booted by a BIOS.
const CODE: [u8; 129] = [
    0x0E, 0x1F, 0xBE, 0x77, 0x7C, 0xAC, 0x22, 0xC0, 0x74, 0x0B, 0x56, 0xB4, 0x0E, 0xBB, 0x07, 0x00,
    0xCD, 0x10, 0x5E, 0xEB, 0xF0, 0x32, 0xE4, 0xCD, 0x16, 0xCD, 0x19, 0xEB, 0xFE, 0x54, 0x68, 0x69,
    0x73, 0x20, 0x69, 0x73, 0x20, 0x6E, 0x6F, 0x74, 0x20, 0x61, 0x20, 0x62, 0x6F, 0x6F, 0x74, 0x61,
    0x62, 0x6C, 0x65, 0x20, 0x64, 0x69, 0x73, 0x6B, 0x2E, 0x20, 0x20, 0x50, 0x6C, 0x65, 0x61, 0x73,
    0x65, 0x20, 0x69, 0x6E, 0x73, 0x65, 0x72, 0x74, 0x20, 0x61, 0x20, 0x62, 0x6F, 0x6F, 0x74, 0x61,
    0x62, 0x6C, 0x65, 0x20, 0x66, 0x6C, 0x6F, 0x70, 0x70, 0x79, 0x20, 0x61, 0x6E, 0x64, 0x0D, 0x0A,
    0x70, 0x72, 0x65, 0x73, 0x73, 0x20, 0x61, 0x6E, 0x79, 0x20, 0x6B, 0x65, 0x79, 0x20, 0x74, 0x6F,
    0x20, 0x74, 0x72, 0x79, 0x20, 0x61, 0x67, 0x61, 0x69, 0x6E, 0x20, 0x2E, 0x2E, 0x2E, 0x20, 0x0D,
    0x0A,
];

/// Encodes the boot sector of a FAT32 volume.
pub(crate) fn sector(layout: &FatLayout, label: VolumeLabel) -> Result<[u8; SECTOR_BYTES]> {
    let mut boot = [0_u8; SECTOR_BYTES];
    let spc = u8::try_from(layout.spc.get()).map_err(|_conversion_error| image_overflow())?;
    let reserved = u16::try_from(layout.reserved_sectors.get())
        .map_err(|_conversion_error| image_overflow())?;
    let total_sectors =
        u32::try_from(layout.total_sectors.get()).map_err(|_conversion_error| image_overflow())?;
    let fat_sectors =
        u32::try_from(layout.fat_sectors.get()).map_err(|_conversion_error| image_overflow())?;
    let bytes_per_sector =
        u16::try_from(SECTOR_SIZE).map_err(|_conversion_error| image_overflow())?;
    let fat_count = u8::try_from(FAT_COUNT).map_err(|_conversion_error| image_overflow())?;
    byte_access::write::bytes(&mut boot, 0, &[0xEB, 0x58, 0x90])?;
    byte_access::write::bytes(&mut boot, 3, b"MSWIN4.1")?;
    byte_access::write::u16_le(&mut boot, 11, bytes_per_sector)?;
    byte_access::write::byte(&mut boot, 13, spc)?;
    byte_access::write::u16_le(&mut boot, 14, reserved)?;
    byte_access::write::byte(&mut boot, 16, fat_count)?;
    byte_access::write::byte(&mut boot, 21, MEDIA)?;
    byte_access::write::u16_le(&mut boot, 24, SECTORS_PER_TRACK)?;
    byte_access::write::u16_le(&mut boot, 26, HEADS)?;
    byte_access::write::u32_le(&mut boot, 32, total_sectors)?;
    byte_access::write::u32_le(&mut boot, 36, fat_sectors)?;
    byte_access::write::u32_le(&mut boot, 44, ROOT_CLUSTER.get())?;
    byte_access::write::u16_le(&mut boot, 48, FSINFO_SECTOR)?;
    byte_access::write::u16_le(&mut boot, 50, BACKUP_BOOT_SECTOR)?;
    byte_access::write::byte(&mut boot, 64, DRIVE_NUMBER)?;
    byte_access::write::byte(&mut boot, 66, EXTENDED_SIGNATURE)?;
    byte_access::write::u32_le(&mut boot, 67, VOLUME_ID)?;
    byte_access::write::bytes(&mut boot, 71, label.as_bytes())?;
    byte_access::write::bytes(&mut boot, 82, b"FAT32   ")?;
    byte_access::write::bytes(&mut boot, 90, &CODE)?;
    byte_access::write::bytes(&mut boot, 510, &[0x55, 0xAA])?;

    Ok(boot)
}

/// Encodes the `FSInfo` sector of a FAT32 volume.
pub(crate) fn fsinfo(info: FsInfo) -> Result<[u8; SECTOR_BYTES]> {
    let mut sector = [0_u8; SECTOR_BYTES];
    byte_access::write::u32_le(&mut sector, 0, FSINFO_LEAD)?;
    byte_access::write::u32_le(&mut sector, 484, FSINFO_STRUCT)?;
    byte_access::write::u32_le(&mut sector, 488, info.free_clusters)?;
    byte_access::write::u32_le(&mut sector, 492, info.next_free)?;
    byte_access::write::u32_le(&mut sector, 508, FSINFO_TRAIL)?;

    Ok(sector)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::FAT_ENTRY_SIZE;
    use crate::units::SectorCount;

    fn sample_layout() -> FatLayout {
        FatLayout {
            total_sectors: SectorCount::new(139_528),
            reserved_sectors: SectorCount::new(8),
            fat_sectors: SectorCount::new(546),
            spc: SectorCount::new(2),
            data_cluster_count: 69_214,
        }
    }

    #[test]
    fn boot_sector_describes_the_volume() {
        // ARRANGE
        let layout = sample_layout();
        let label = VolumeLabel::DEFAULT;

        // ACT
        let boot = sector(&layout, label).expect("boot sector must encode");

        // ASSERT
        assert_eq!(boot.get(0..3), Some(&[0xEB, 0x58, 0x90][..]), "jump");
        assert_eq!(boot.get(3..11), Some(&b"MSWIN4.1"[..]), "OEM ID");
        assert_eq!(
            byte_access::read::u16_le(&boot, 11).unwrap(),
            512,
            "bytes per sector"
        );
        assert_eq!(boot.get(13), Some(&2), "sectors per cluster");
        assert_eq!(
            byte_access::read::u16_le(&boot, 14).unwrap(),
            8,
            "reserved sectors"
        );
        assert_eq!(boot.get(16), Some(&2), "FAT copies");
        assert_eq!(
            byte_access::read::u16_le(&boot, 17).unwrap(),
            0,
            "root entries (FAT32)"
        );
        assert_eq!(boot.get(21), Some(&MEDIA), "media descriptor");
        assert_eq!(
            byte_access::read::u16_le(&boot, 22).unwrap(),
            0,
            "FAT size 16 (FAT32)"
        );
        assert_eq!(
            byte_access::read::u32_le(&boot, 32).unwrap(),
            139_528,
            "total sectors"
        );
        assert_eq!(
            byte_access::read::u32_le(&boot, 36).unwrap(),
            546,
            "FAT size 32"
        );
        assert_eq!(
            byte_access::read::u32_le(&boot, 44).unwrap(),
            ROOT_CLUSTER.get(),
            "root cluster"
        );
        assert_eq!(
            byte_access::read::u16_le(&boot, 48).unwrap(),
            FSINFO_SECTOR,
            "FSInfo sector"
        );
        assert_eq!(
            byte_access::read::u16_le(&boot, 50).unwrap(),
            BACKUP_BOOT_SECTOR,
            "backup sector"
        );
        assert_eq!(boot.get(64), Some(&DRIVE_NUMBER), "drive number");
        assert_eq!(boot.get(66), Some(&EXTENDED_SIGNATURE), "boot signature");
        assert_eq!(
            byte_access::read::u32_le(&boot, 67).unwrap(),
            VOLUME_ID,
            "volume id"
        );
        assert_eq!(
            boot.get(71..82),
            Some(&label.as_bytes()[..]),
            "volume label"
        );
        assert_eq!(boot.get(82..90), Some(&b"FAT32   "[..]), "filesystem type");
        assert_eq!(
            boot.get(510..512),
            Some(&[0x55, 0xAA][..]),
            "boot signature"
        );
    }

    #[test]
    fn boot_sector_geometry_matches_the_layout() {
        // ARRANGE
        let layout = sample_layout();

        // ACT
        let boot = sector(&layout, VolumeLabel::DEFAULT).expect("boot sector must encode");

        // ASSERT
        let reserved = u64::from(byte_access::read::u16_le(&boot, 14).unwrap());
        let fats = u64::from(byte_access::read::u32_le(&boot, 36).unwrap())
            .checked_mul(2)
            .expect("two FAT sectors must fit");
        let clusters = u64::from(byte_access::read::u32_le(&boot, 32).unwrap())
            .checked_sub(reserved)
            .and_then(|sectors| sectors.checked_sub(fats))
            .expect("reserved and FAT sectors must fit")
            .div_euclid(2);
        assert_eq!(clusters, layout.data_cluster_count, "data clusters");
        assert!(
            u64::from(byte_access::read::u32_le(&boot, 36).unwrap())
                .checked_mul(SECTOR_SIZE)
                .expect("FAT bytes must fit")
                >= layout
                    .data_cluster_count
                    .checked_mul(FAT_ENTRY_SIZE)
                    .expect("FAT entry bytes must fit"),
            "the FAT must hold one entry per data cluster"
        );
    }

    #[test]
    fn fsinfo_carries_the_free_space_accounting() {
        // ARRANGE
        let info = FsInfo {
            free_clusters: 4_096,
            next_free: 65_118,
        };

        // ACT
        let encoded = fsinfo(info).expect("fsinfo must encode");

        // ASSERT
        assert_eq!(
            byte_access::read::u32_le(&encoded, 0).unwrap(),
            FSINFO_LEAD,
            "lead signature"
        );
        assert_eq!(
            byte_access::read::u32_le(&encoded, 484).unwrap(),
            FSINFO_STRUCT,
            "structure signature"
        );
        assert_eq!(
            byte_access::read::u32_le(&encoded, 488).unwrap(),
            4_096,
            "free clusters"
        );
        assert_eq!(
            byte_access::read::u32_le(&encoded, 492).unwrap(),
            65_118,
            "next free cluster"
        );
        assert_eq!(
            byte_access::read::u32_le(&encoded, 508).unwrap(),
            FSINFO_TRAIL,
            "trail signature"
        );
    }

    #[test]
    fn backup_sector_fits_in_the_reserved_region() {
        // ARRANGE
        let layout = sample_layout();

        // ACT
        let needed = u64::from(BACKUP_BOOT_SECTOR)
            .checked_add(1)
            .expect("backup boot sector must fit");

        // ASSERT
        assert!(
            layout.reserved_sectors.get() >= needed,
            "the reserved region must hold the backup boot sector"
        );
    }
}
