#![cfg(test)]

//! Independent FAT32 reader and conformance assertions shared by the fatfs tests.

use std::collections::HashSet;
use std::sync::OnceLock;

use fatfs::arena::Scratch;
use fatfs::builder::{self, image_size_for};
use fatfs::types::{FileMeta, VolumeLabel};

/// Raspberry Pi device tree blob names used by the image fixtures.
pub(crate) const RASPBERRY_PI_DTBS: [&str; 20] = [
    "bcm2708-rpi-b.dtb",
    "bcm2708-rpi-b-plus.dtb",
    "bcm2708-rpi-b-rev1.dtb",
    "bcm2708-rpi-cm.dtb",
    "bcm2708-rpi-zero.dtb",
    "bcm2708-rpi-zero-w.dtb",
    "bcm2709-rpi-2-b.dtb",
    "bcm2709-rpi-cm2.dtb",
    "bcm2710-rpi-2-b.dtb",
    "bcm2710-rpi-3-b.dtb",
    "bcm2710-rpi-3-b-plus.dtb",
    "bcm2710-rpi-cm0.dtb",
    "bcm2710-rpi-cm3.dtb",
    "bcm2710-rpi-zero-2.dtb",
    "bcm2710-rpi-zero-2-w.dtb",
    "bcm2711-rpi-400.dtb",
    "bcm2711-rpi-4-b.dtb",
    "bcm2711-rpi-cm4.dtb",
    "bcm2711-rpi-cm4-io.dtb",
    "bcm2711-rpi-cm4s.dtb",
];

/// FAT volume label the frozen fixture images are generated with.
pub(crate) const VOLUME_LABEL: VolumeLabel = VolumeLabel::new(*b"TEST       ");

/// Bytes in one FAT sector.
pub(crate) const SECTOR_SIZE: usize = 512;
/// Bytes in one directory entry.
pub(crate) const ENTRY_SIZE: usize = 32;
/// Attribute value of a long file name entry.
pub(crate) const ATTR_LFN: u8 = 0x0F;
/// Attribute bit of a directory.
pub(crate) const ATTR_DIRECTORY: u8 = 0x10;
/// Attribute value of the volume label entry.
pub(crate) const ATTR_VOLUME_ID: u8 = 0x08;
// Deepest directory level the reader walks.
const MAX_DEPTH: usize = 4;
// End-of-chain threshold of the FAT.
const EOC: u32 = 0x0FFF_FFF8;

/// One directory entry as found on disk.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// Path relative to the volume root.
    pub(crate) path: String,
    /// Name decoded from the LFN entries, or the 8.3 name when they are absent.
    pub(crate) long_name: String,
    /// Raw 8.3 name field.
    pub(crate) short_name: [u8; 11],
    /// Attribute byte.
    pub(crate) attr: u8,
    /// First cluster.
    pub(crate) cluster: u32,
    /// Declared size in bytes.
    pub(crate) size: u32,
    /// Creation, access and write dates.
    pub(crate) dates: [u16; 3],
    /// Whether the LFN entries of this name are well formed.
    pub(crate) lfn_ok: bool,
}

impl Entry {
    /// Returns whether the entry is a file.
    pub(crate) fn is_file(&self) -> bool {
        self.attr & ATTR_DIRECTORY == 0
    }
}

/// A parsed FAT32 volume.
pub(crate) struct Volume<'a> {
    bytes: &'a [u8],
    fat: OnceLock<Vec<u32>>,
}

impl<'a> Volume<'a> {
    /// Wraps a raw volume image.
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            fat: OnceLock::new(),
        }
    }

    /// Length of the volume image in bytes.
    pub(crate) fn image_len(&self) -> usize {
        self.bytes.len()
    }

    /// Bytes per logical sector from the BPB.
    pub(crate) fn bytes_per_sector(&self) -> usize {
        usize::from(
            bytewise::read::u16_le(self.bytes, 11).expect("boot sector must hold bytes per sector"),
        )
    }

    /// Sectors per cluster from the BPB.
    pub(crate) fn sectors_per_cluster(&self) -> usize {
        usize::from(
            bytewise::read::byte(self.bytes, 13)
                .expect("boot sector must hold sectors per cluster"),
        )
    }

    /// Reserved sector count from the BPB.
    pub(crate) fn reserved_sectors(&self) -> usize {
        usize::from(
            bytewise::read::u16_le(self.bytes, 14).expect("boot sector must hold reserved sectors"),
        )
    }

    /// Number of FAT copies from the BPB.
    pub(crate) fn fat_count(&self) -> usize {
        usize::from(bytewise::read::byte(self.bytes, 16).expect("boot sector must hold FAT count"))
    }

    /// Sectors per FAT from the BPB.
    pub(crate) fn fat_sectors(&self) -> usize {
        usize::try_from(
            bytewise::read::u32_le(self.bytes, 36).expect("boot sector must hold FAT size"),
        )
        .expect("FAT sector count fits usize")
    }

    /// Total sectors from the BPB.
    pub(crate) fn total_sectors(&self) -> u32 {
        bytewise::read::u32_le(self.bytes, 32).expect("boot sector must hold total sectors")
    }

    /// Root directory cluster from the BPB.
    pub(crate) fn root_cluster(&self) -> u32 {
        bytewise::read::u32_le(self.bytes, 44).expect("boot sector must hold root cluster")
    }

    /// `FSInfo` sector from the BPB.
    pub(crate) fn fsinfo_sector(&self) -> usize {
        usize::from(
            bytewise::read::u16_le(self.bytes, 48).expect("boot sector must hold FSInfo sector"),
        )
    }

    /// Backup boot sector from the BPB.
    pub(crate) fn backup_boot_sector(&self) -> usize {
        usize::from(
            bytewise::read::u16_le(self.bytes, 50)
                .expect("boot sector must hold backup boot sector"),
        )
    }

    /// Volume label from the BPB.
    pub(crate) fn label(&self) -> [u8; 11] {
        array(
            self.bytes
                .get(71..82)
                .expect("boot sector must hold volume label"),
        )
    }

    /// Bytes per cluster.
    pub(crate) fn cluster_bytes(&self) -> usize {
        self.bytes_per_sector()
            .saturating_mul(self.sectors_per_cluster())
    }

    /// Byte offset of the data region.
    pub(crate) fn data_offset(&self) -> usize {
        let fats = self.fat_count().saturating_mul(self.fat_sectors());

        self.reserved_sectors()
            .saturating_add(fats)
            .saturating_mul(self.bytes_per_sector())
    }

    /// Number of data clusters.
    pub(crate) fn cluster_count(&self) -> usize {
        let fats = self.fat_count().saturating_mul(self.fat_sectors());
        let overhead = self.reserved_sectors().saturating_add(fats);
        let sectors = usize::try_from(self.total_sectors())
            .expect("total sector count fits usize")
            .saturating_sub(overhead);

        sectors.div_euclid(self.sectors_per_cluster())
    }

    /// Free cluster count from the `FSInfo` sector.
    pub(crate) fn free_clusters(&self) -> u32 {
        let offset = self
            .fsinfo_sector()
            .saturating_mul(self.bytes_per_sector())
            .saturating_add(488);

        bytewise::read::u32_le(self.bytes, offset)
            .expect("FSInfo sector must hold free cluster count")
    }

    /// One sector of the image.
    pub(crate) fn sector(&self, index: usize) -> &'a [u8] {
        let start = index.saturating_mul(SECTOR_SIZE);

        self.bytes
            .get(start..start.saturating_add(SECTOR_SIZE))
            .expect("sector must be present in image")
    }

    /// Data bytes of one cluster.
    pub(crate) fn cluster_data(&self, cluster: u32) -> &'a [u8] {
        let index = usize::try_from(cluster.saturating_sub(2)).expect("cluster index fits usize");
        let start = self
            .data_offset()
            .saturating_add(self.cluster_bytes().saturating_mul(index));

        self.bytes
            .get(start..start.saturating_add(self.cluster_bytes()))
            .expect("cluster must be present in image")
    }

    /// The first FAT copy, limited to the valid data clusters.
    pub(crate) fn fat(&self) -> &[u32] {
        self.fat.get_or_init(|| {
            let start = self
                .reserved_sectors()
                .saturating_mul(self.bytes_per_sector());

            (0..=self.cluster_count().saturating_add(1))
                .map(|index| {
                    bytewise::read::u32_le(
                        self.bytes,
                        start.saturating_add(index.saturating_mul(4)),
                    )
                    .expect("FAT entry must be present in image")
                        & 0x0FFF_FFFF
                })
                .collect()
        })
    }

    /// Follows a cluster chain until its end marker.
    pub(crate) fn chain(&self, start: u32) -> Vec<u32> {
        let fat = self.fat();
        let mut chain = Vec::new();
        let mut current = Some(start);
        while let Some(cluster) = current.filter(|&cluster| cluster >= 2) {
            chain.push(cluster);
            current = next_in_chain(fat, cluster);
        }

        chain
    }

    /// Concatenated bytes of a cluster chain.
    pub(crate) fn chain_data(&self, start: u32) -> Vec<u8> {
        self.chain(start)
            .into_iter()
            .flat_map(|cluster| self.cluster_data(cluster).to_vec())
            .collect()
    }

    /// Volume label entries found in the root directory.
    pub(crate) fn label_entries(&self) -> Vec<[u8; 11]> {
        raw_dir(self, self.root_cluster())
            .into_iter()
            .filter(|entry| {
                bytewise::read::byte(entry, 11).expect("directory entry must hold attribute byte")
                    == ATTR_VOLUME_ID
            })
            .map(|entry| array(&entry))
            .collect()
    }

    /// Every entry of the volume, excluding `.`, `..` and volume labels.
    pub(crate) fn entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        walk(self, self.root_cluster(), "", &mut entries, 0);

        entries
    }
}

/// Builds a volume from `(path, payload)` pairs, sized by the public API.
pub(crate) fn build_image(files: &[(&str, &[u8])]) -> Vec<u8> {
    build_image_with_fill(files, 0)
}

/// Builds a volume whose arena is pre-filled with `fill` before precomputation.
pub(crate) fn build_image_with_fill(files: &[(&str, &[u8])], fill: u64) -> Vec<u8> {
    let total = files
        .iter()
        .map(|&(_, payload)| u64::try_from(payload.len()).expect("payload length fits u64"))
        .sum::<u64>();
    let image_size = image_size_for(total).expect("image size must compute");

    build_sized_with_fill(files, image_size, fill)
}

fn build_sized_with_fill(files: &[(&str, &[u8])], image_size: u64, fill: u64) -> Vec<u8> {
    let metas: Vec<FileMeta<'_>> = files
        .iter()
        .map(|&(path, payload)| {
            FileMeta::new(
                path,
                u64::try_from(payload.len()).expect("payload length fits u64"),
            )
        })
        .collect();
    let mut words = vec![fill; Scratch::words_for(&metas)];
    let precomputed =
        builder::precompute(&metas, image_size, VOLUME_LABEL, Scratch::new(&mut words))
            .expect("precompute must succeed");
    let mut readers: Vec<&[u8]> = files.iter().map(|&(_, payload)| payload).collect();
    let mut out = Vec::new();
    builder::build(&precomputed, &mut readers, &mut out).expect("build must succeed");

    out
}

/// Asserts that the boot sector describes a FAT32 volume.
pub(crate) fn assert_boot_sector(volume: &Volume<'_>) {
    assert_eq!(volume.bytes_per_sector(), SECTOR_SIZE, "bytes per sector");
    assert_eq!(volume.fat_count(), 2, "FAT copies");
    assert_eq!(volume.root_cluster(), 2, "root cluster");
    assert_eq!(volume.fsinfo_sector(), 1, "FSInfo sector");
    assert_eq!(volume.backup_boot_sector(), 6, "backup boot sector");
    assert_eq!(volume.sector(0).get(510..512), Some(&[0x55, 0xAA][..]));
    assert_eq!(volume.sector(0).get(82..90), Some(&b"FAT32   "[..]));
    assert_eq!(
        usize::try_from(volume.total_sectors())
            .expect("total sector count fits usize")
            .saturating_mul(SECTOR_SIZE),
        volume.image_len(),
        "total sectors must cover the image"
    );
    assert!(
        volume.cluster_count() >= 0xFFF5,
        "FAT32 needs at least 65525 clusters, got {}",
        volume.cluster_count()
    );
}

/// Asserts that the backup boot sector copies the primary one.
pub(crate) fn assert_backup_boot_sector(volume: &Volume<'_>) {
    assert_eq!(
        volume.sector(0),
        volume.sector(volume.backup_boot_sector()),
        "the backup boot sector must copy sector 0"
    );
}

/// Asserts that the `FSInfo` free count matches the FAT.
pub(crate) fn assert_fsinfo(volume: &Volume<'_>) {
    let free = volume
        .fat()
        .iter()
        .skip(2)
        .filter(|&&entry| entry == 0)
        .count();
    assert_eq!(
        usize::try_from(volume.free_clusters()).expect("free cluster count fits usize"),
        free,
        "FSInfo free cluster count"
    );
}

/// Asserts that the volume label is consistent and distinct from directory names.
pub(crate) fn assert_label(volume: &Volume<'_>, entries: &[Entry]) {
    let label = volume.label();
    let labels = volume.label_entries();
    assert_eq!(labels.len(), 1, "exactly one label entry");
    assert_eq!(labels.first(), Some(&label), "BPB and root label agree");
    let collisions = entries
        .iter()
        .filter(|entry| !entry.is_file())
        .filter(|entry| entry.short_name == label)
        .count();
    assert_eq!(
        collisions, 0,
        "the label must not collide with a directory name"
    );
}

/// Asserts that every 8.3 alias of a directory is unique.
pub(crate) fn assert_unique_short_names(entries: &[Entry]) {
    let mut seen: HashSet<(String, [u8; 11])> = HashSet::new();
    for entry in entries {
        let parent = entry
            .path
            .rsplit_once('/')
            .map_or(String::new(), |(dir, _)| dir.to_owned());
        assert!(
            seen.insert((parent.clone(), entry.short_name)),
            "duplicate 8.3 alias {} in {parent:?} for {}",
            short_alias(&entry.short_name),
            entry.path
        );
    }
}

/// Asserts that looking a file up by its 8.3 alias finds that very file.
pub(crate) fn assert_short_name_lookup(entries: &[Entry]) {
    for entry in entries {
        let found = entries.iter().find(|other| {
            other.short_name == entry.short_name && same_parent(&other.path, &entry.path)
        });
        assert_eq!(
            found.map(|found| found.path.as_str()),
            Some(entry.path.as_str()),
            "8.3 lookup of {}",
            entry.path
        );
    }
}

/// Asserts that every LFN entry belongs to its 8.3 entry.
pub(crate) fn assert_lfn_checksums(entries: &[Entry]) {
    for entry in entries {
        assert!(
            entry.lfn_ok,
            "the LFN entries of {} must match its 8.3 checksum",
            entry.path
        );
    }
}

/// Asserts that every timestamp is a valid FAT date.
pub(crate) fn assert_timestamps(entries: &[Entry]) {
    for entry in entries {
        for date in entry.dates {
            let month = date.wrapping_shr(5) & 0xF;
            let day = date & 0x1F;
            assert!(
                (1..=12).contains(&month) && (1..=31).contains(&day),
                "invalid FAT date {date:#06x} on {}",
                entry.path
            );
        }
    }
}

/// Asserts that chains match the declared sizes and never overlap.
pub(crate) fn assert_chains(volume: &Volume<'_>, entries: &[Entry]) {
    let mut used: HashSet<u32> = volume.chain(volume.root_cluster()).into_iter().collect();
    for entry in entries {
        let chain = volume.chain(entry.cluster);
        if entry.is_file() {
            let expected = usize::try_from(entry.size)
                .expect("entry size fits usize")
                .div_ceil(volume.cluster_bytes());
            assert_eq!(
                chain.len(),
                expected,
                "chain length of {} ({} bytes)",
                entry.path,
                entry.size
            );
        }
        for cluster in chain {
            assert!(
                used.insert(cluster),
                "cluster {cluster} is shared by {}",
                entry.path
            );
        }
    }
}

/// Asserts that the allocated clusters are exactly the reachable ones.
pub(crate) fn assert_no_lost_clusters(volume: &Volume<'_>, entries: &[Entry]) {
    let mut reachable: HashSet<u32> = volume.chain(volume.root_cluster()).into_iter().collect();
    for entry in entries {
        reachable.extend(volume.chain(entry.cluster));
    }
    let allocated = volume
        .fat()
        .iter()
        .skip(2)
        .filter(|&&entry| entry != 0)
        .count();
    assert_eq!(
        reachable.len(),
        allocated,
        "every allocated cluster must be reachable"
    );
}

/// Asserts that the file contents were streamed at their declared offsets.
pub(crate) fn assert_contents(volume: &Volume<'_>, expected: &[(&str, &[u8])]) {
    let entries = volume.entries();
    for &(path, payload) in expected {
        let found = entries
            .iter()
            .find(|entry| entry.path.eq_ignore_ascii_case(path));
        assert!(found.is_some(), "missing entry {path}");
        let data = found.map_or_else(Vec::new, |entry| volume.chain_data(entry.cluster));
        assert_eq!(
            data.get(..payload.len()),
            Some(payload),
            "content of {path}"
        );
    }
}

/// Runs every structural assertion on a volume.
pub(crate) fn assert_conformant(volume: &Volume<'_>) {
    let entries = volume.entries();
    assert_boot_sector(volume);
    assert_backup_boot_sector(volume);
    assert_fsinfo(volume);
    assert_label(volume, &entries);
    assert_unique_short_names(&entries);
    assert_short_name_lookup(&entries);
    assert_lfn_checksums(&entries);
    assert_timestamps(&entries);
    assert_chains(volume, &entries);
    assert_no_lost_clusters(volume, &entries);
}

/// Renders the 8.3 name field as `BASE.EXT`.
pub(crate) fn short_alias(name: &[u8; 11]) -> String {
    let base = String::from_utf8_lossy(name.get(..8).expect("8.3 name must hold base"))
        .trim_end()
        .to_owned();
    let ext = String::from_utf8_lossy(name.get(8..).expect("8.3 name must hold extension"))
        .trim_end()
        .to_owned();
    if ext.is_empty() {
        return base;
    }

    format!("{base}.{ext}")
}

fn walk(volume: &Volume<'_>, start: u32, prefix: &str, out: &mut Vec<Entry>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    let parsed = parse_dir(volume, start, prefix);
    let subdirs: Vec<(u32, String)> = parsed
        .iter()
        .filter(|entry| !entry.is_file())
        .map(|entry| (entry.cluster, entry.path.clone()))
        .collect();
    out.extend(parsed);
    for (cluster, path) in subdirs {
        walk(
            volume,
            cluster,
            &format!("{path}/"),
            out,
            depth.saturating_add(1),
        );
    }
}

fn parse_dir(volume: &Volume<'_>, start: u32, prefix: &str) -> Vec<Entry> {
    let mut pending: Vec<[u8; ENTRY_SIZE]> = Vec::new();
    let mut out = Vec::new();
    for raw in raw_dir(volume, start).into_iter().take_while(|raw| {
        bytewise::read::byte(raw, 0).expect("directory entry must hold name byte") != 0
    }) {
        if bytewise::read::byte(&raw, 11).expect("directory entry must hold attribute byte")
            == ATTR_LFN
        {
            pending.push(raw);
            continue;
        }
        if let Some(entry) = parse_entry(&raw, &pending, prefix) {
            out.push(entry);
        }
        pending.clear();
    }

    out
}

fn parse_entry(
    raw: &[u8; ENTRY_SIZE],
    pending: &[[u8; ENTRY_SIZE]],
    prefix: &str,
) -> Option<Entry> {
    let short_name = array(raw);
    let lfn_ok = lfn_is_valid(pending, &short_name);
    let long_name = if lfn_ok && !pending.is_empty() {
        decode_lfn(pending)
    } else {
        short_alias(&short_name)
    };
    let attr = bytewise::read::byte(raw, 11).expect("directory entry must hold attribute byte");
    let is_visible = long_name != "." && long_name != ".." && attr != ATTR_VOLUME_ID;
    let path = format!("{prefix}{long_name}");
    let entry = Entry {
        path,
        long_name,
        short_name,
        attr,
        cluster: (u32::from(
            bytewise::read::u16_le(raw, 20).expect("directory entry must hold cluster high word"),
        )
        .wrapping_shl(16))
            | u32::from(
                bytewise::read::u16_le(raw, 26)
                    .expect("directory entry must hold cluster low word"),
            ),
        size: bytewise::read::u32_le(raw, 28).expect("directory entry must hold file size"),
        dates: [
            bytewise::read::u16_le(raw, 16).expect("directory entry must hold creation date"),
            bytewise::read::u16_le(raw, 18).expect("directory entry must hold access date"),
            bytewise::read::u16_le(raw, 24).expect("directory entry must hold write date"),
        ],
        lfn_ok,
    };

    is_visible.then_some(entry)
}

fn raw_dir(volume: &Volume<'_>, start: u32) -> Vec<[u8; ENTRY_SIZE]> {
    volume
        .chain_data(start)
        .chunks(ENTRY_SIZE)
        .filter(|chunk| chunk.len() == ENTRY_SIZE)
        .map(array)
        .collect()
}

fn next_in_chain(fat: &[u32], cluster: u32) -> Option<u32> {
    let next = *fat.get(usize::try_from(cluster).ok()?)?;
    if next >= EOC {
        return None;
    }

    Some(next)
}

fn same_parent(left: &str, right: &str) -> bool {
    left.rsplit_once('/').map(|(dir, _)| dir) == right.rsplit_once('/').map(|(dir, _)| dir)
}

fn lfn_is_valid(entries: &[[u8; ENTRY_SIZE]], short_name: &[u8; 11]) -> bool {
    if entries.is_empty() {
        return true;
    }
    let checksum = lfn_checksum(short_name);
    let ordinals: Vec<u8> = entries
        .iter()
        .map(|entry| bytewise::read::byte(entry, 0).expect("LFN entry must hold ordinal"))
        .collect();
    let total = ordinals.first().map_or(0, |ordinal| ordinal & 0x3F);
    let flags_ok = ordinals.first().is_some_and(|ordinal| ordinal & 0x40 != 0);
    let checksums_ok = entries.iter().all(|entry| {
        bytewise::read::byte(entry, 13).expect("LFN entry must hold checksum") == checksum
    });
    let order_ok = ordinals.iter().enumerate().all(|(index, ordinal)| {
        ordinal & 0x3F
            == total.saturating_sub(u8::try_from(index).expect("LFN entry count fits u8"))
    });

    flags_ok && checksums_ok && order_ok && usize::from(total) == ordinals.len()
}

fn lfn_checksum(name: &[u8; 11]) -> u8 {
    let mut sum = 0_u8;
    for &byte in name {
        sum = sum.rotate_right(1).wrapping_add(byte);
    }

    sum
}

fn decode_lfn(entries: &[[u8; ENTRY_SIZE]]) -> String {
    let mut name = String::new();
    for code in entries.iter().rev().flat_map(fragment_codes) {
        if code == 0 || code == 0xFFFF {
            break;
        }
        name.push(char::from_u32(u32::from(code)).unwrap_or('\u{FFFD}'));
    }

    name
}

fn fragment_codes(entry: &[u8; ENTRY_SIZE]) -> impl Iterator<Item = u16> + '_ {
    const OFFSETS: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

    OFFSETS.into_iter().map(move |offset| {
        bytewise::read::u16_le(entry, offset).expect("LFN entry must hold code unit")
    })
}

fn array<const N: usize>(src: &[u8]) -> [u8; N] {
    let mut out = [0_u8; N];
    for (slot, &byte) in out.iter_mut().zip(src) {
        *slot = byte;
    }

    out
}
