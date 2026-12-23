//! 8.3 short-name encoding.

/// Length in bytes of the 8.3 name field of a directory entry.
pub(crate) const NAME_LEN: usize = 11;

// Capacity of the uppercase scratch buffer.
const UPPER_CAP: usize = 512;
// Longest base name kept in the 8.3 field.
const BASE_MAX: usize = 8;
// Longest extension kept in the 8.3 field.
const EXT_MAX: usize = 3;
// Characters kept verbatim in an 8.3 name.
const VALID: &[u8] = b"_^$~!#%&-@'(){}";

/// Uppercased and split view of a name, reusable across alias candidates.
pub(crate) struct Normalized {
    upper: [u8; UPPER_CAP],
    len: usize,
    complete: bool,
    root_end: usize,
    ext_start: usize,
}

impl Normalized {
    /// Uppercases and splits `name` once.
    pub(crate) fn new(name: &str) -> Self {
        let mut upper = [0_u8; UPPER_CAP];
        let written = uppercase(name, &mut upper);
        let len = written.unwrap_or(UPPER_CAP);
        let (root_end, ext_start) = split_bounds(upper.get(..len).unwrap_or(&upper));

        Self {
            upper,
            len,
            complete: written.is_some(),
            root_end,
            ext_start,
        }
    }

    /// Returns the plain 8.3 form of the normalized name, if it fits.
    pub(crate) fn identity(&self) -> Option<[u8; NAME_LEN]> {
        if !self.complete {
            return None;
        }
        let root = self.root();
        let ext = self.ext();
        if root.len() > BASE_MAX || ext.len() > EXT_MAX {
            return None;
        }
        if root.iter().chain(ext).any(|&byte| sanitize(byte) != byte) {
            return None;
        }

        Some(self.field(BASE_MAX))
    }

    /// Returns the numeric-tail form of the normalized name.
    pub(crate) fn tailed(&self, tail: u32) -> [u8; NAME_LEN] {
        let suffix = digits(tail).saturating_add(1);
        // A tail wider than the base clamps the kept root to zero characters.
        let base_max = BASE_MAX.saturating_sub(suffix);
        let used = self.root().len().min(base_max);
        let mut alias = self.field(used);
        if let Some(slot) = alias.get_mut(used) {
            *slot = b'~';
        }
        write_tail(&mut alias, used, tail);

        alias
    }

    fn root(&self) -> &[u8] {
        self.upper.get(..self.root_end).unwrap_or(&[])
    }

    fn ext(&self) -> &[u8] {
        self.upper.get(self.ext_start..self.len).unwrap_or(&[])
    }

    fn field(&self, root_max: usize) -> [u8; NAME_LEN] {
        let mut alias = [b' '; NAME_LEN];
        for (slot, &byte) in alias.iter_mut().take(root_max).zip(self.root()) {
            *slot = sanitize(byte);
        }
        for (slot, &byte) in alias.iter_mut().skip(BASE_MAX).zip(self.ext()) {
            *slot = sanitize(byte);
        }

        alias
    }
}

/// Returns whether `alias` is the plain 8.3 form of `name`.
pub(crate) fn fits(alias: &[u8; NAME_LEN], name: &str) -> bool {
    identity(name).is_some_and(|identity| identity == *alias)
}

pub(crate) fn identity(name: &str) -> Option<[u8; NAME_LEN]> {
    Normalized::new(name).identity()
}

fn write_tail(alias: &mut [u8; NAME_LEN], used: usize, tail: u32) {
    let Some(first_digit) = used.checked_add(1) else {
        return;
    };
    let Some(mut slot) = first_digit.checked_add(digits(tail)) else {
        return;
    };
    let mut rest = tail;
    while slot > first_digit {
        let Some(next) = slot.checked_sub(1) else {
            return;
        };
        slot = next;
        let Some(byte) = alias.get_mut(slot) else {
            return;
        };
        let Some(digit) = u8::try_from(rest.rem_euclid(10))
            .ok()
            .and_then(|digit| b'0'.checked_add(digit))
        else {
            return;
        };
        *byte = digit;
        rest = rest.div_euclid(10);
    }
}

const fn digits(value: u32) -> usize {
    let mut rest = value;
    let mut count = 1_usize;
    while rest >= 10 {
        rest = rest.div_euclid(10);
        count = count.saturating_add(1);
    }

    count
}

fn uppercase(name: &str, buf: &mut [u8; UPPER_CAP]) -> Option<usize> {
    let mut len = 0_usize;
    for upper in name.chars().flat_map(char::to_uppercase) {
        let mut scratch = [0_u8; 4];
        for &byte in upper.encode_utf8(&mut scratch).as_bytes() {
            *buf.get_mut(len)? = byte;
            // `get_mut` guarantees `len < UPPER_CAP`, so increment cannot overflow.
            len = len.saturating_add(1);
        }
    }

    Some(len)
}

fn sanitize(byte: u8) -> u8 {
    if byte.is_ascii_alphanumeric() || VALID.contains(&byte) {
        byte
    } else {
        b'_'
    }
}

fn split_bounds(upper: &[u8]) -> (usize, usize) {
    match upper.iter().rposition(|&byte| byte == b'.') {
        Some(dot) if dot > 0 => (dot, dot.saturating_add(1)),
        _ => (upper.len(), upper.len()),
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::borrow::ToOwned as _;
    use alloc::string::String;
    use alloc::vec::Vec;
    use alloc::{format, vec};

    use super::*;
    use crate::name::alias::Allocator;

    fn assigned(names: &[&str]) -> Vec<String> {
        let capacity = names.len().checked_mul(2).expect("alias capacity fits");
        let mut words = vec![0_u64; capacity];
        let mut sorted = vec![0_u64; capacity];
        let mut allocator = Allocator::new(&mut words, &mut sorted);

        names
            .iter()
            .map(|name| {
                let alias = allocator.assign(name).expect("alias must be assigned");
                String::from_utf8_lossy(&alias).into_owned()
            })
            .collect()
    }

    fn unique_count(aliases: &[String]) -> usize {
        let mut sorted = aliases.to_vec();
        sorted.sort();
        sorted.dedup();

        sorted.len()
    }

    #[test]
    fn plain_names_keep_their_identity_alias() {
        // ARRANGE
        let names = ["CONFIG.TXT", "START4.ELF", "U-BOOT.BIN", "OVERLAYS"];

        // ACT
        let aliases = assigned(&names);

        // ASSERT
        assert_eq!(
            aliases,
            vec![
                "CONFIG  TXT".to_owned(),
                "START4  ELF".to_owned(),
                "U-BOOT  BIN".to_owned(),
                "OVERLAYS   ".to_owned(),
            ]
        );
    }

    #[test]
    fn lowercase_8_3_names_keep_the_identity_alias_without_a_tail() {
        // ARRANGE
        let names = ["config.txt", "start4.elf", "u-boot.bin"];

        // ACT
        let aliases = assigned(&names);

        // ASSERT
        assert_eq!(
            aliases,
            vec![
                "CONFIG  TXT".to_owned(),
                "START4  ELF".to_owned(),
                "U-BOOT  BIN".to_owned(),
            ],
            "names that fit 8.3 must not gain an LFN entry"
        );
    }

    #[test]
    fn colliding_names_get_sequential_tails() {
        // ARRANGE
        let names: Vec<String> = (0_usize..12_usize)
            .map(|index| format!("bcm2711-rpi-4-b-{index}.dtb"))
            .collect();
        let borrowed: Vec<&str> = names.iter().map(String::as_str).collect();

        // ACT
        let aliases = assigned(&borrowed);

        // ASSERT
        assert_eq!(
            unique_count(&aliases),
            names.len(),
            "every alias must be distinct"
        );
        assert_eq!(aliases.first().map(String::as_str), Some("BCM271~1DTB"));
        assert_eq!(aliases.get(1).map(String::as_str), Some("BCM271~2DTB"));
        assert_eq!(aliases.get(9).map(String::as_str), Some("BCM27~10DTB"));
        assert_eq!(aliases.get(11).map(String::as_str), Some("BCM27~12DTB"));
    }

    #[test]
    fn plain_alias_colliding_with_an_assigned_tail_gets_its_own_tail() {
        // ARRANGE
        let names = ["bcm2711-rpi-4-b.dtb", "BCM271~1.DTB"];

        // ACT
        let aliases = assigned(&names);

        // ASSERT
        assert_eq!(aliases.first().map(String::as_str), Some("BCM271~1DTB"));
        assert_eq!(
            aliases.get(1).map(String::as_str),
            Some("BCM271~2DTB"),
            "the plain 8.3 name must not reuse an allocated alias"
        );
    }

    #[test]
    fn invalid_characters_are_sanitized_and_force_a_tail() {
        // ARRANGE
        let names = ["a b?.txt"];

        // ACT
        let aliases = assigned(&names);

        // ASSERT
        assert_eq!(
            aliases,
            vec!["A_B_~1  TXT".to_owned()],
            "no embedded spaces may be left before the numeric tail"
        );
    }

    #[test]
    fn leading_dot_names_are_treated_as_extensionless() {
        // ARRANGE
        let names = [".gitignore"];

        // ACT
        let aliases = assigned(&names);

        // ASSERT
        assert_eq!(aliases, vec!["_GITIG~1   ".to_owned()]);
    }

    #[test]
    fn fits_accepts_only_the_identity_form() {
        // ARRANGE
        let mut words = [0_u64; 4];
        let mut sorted = [0_u64; 4];
        let mut allocator = Allocator::new(&mut words, &mut sorted);
        let identity = allocator.assign("CONFIG.TXT").expect("alias");
        let tailed = allocator.assign("config.txt").expect("alias");

        // ACT / ASSERT
        assert!(fits(&identity, "CONFIG.TXT"));
        assert!(fits(&identity, "config.txt"));
        assert!(!fits(&tailed, "config.txt"));
    }

    #[test]
    fn oversized_uppercase_names_truncate_for_tailed_aliases() {
        // ARRANGE
        let name = format!("{}.txt", "a".repeat(510));

        // ACT
        let plain = identity(&name);
        let alias = Normalized::new(&name).tailed(1);

        // ASSERT
        assert!(plain.is_none(), "overflowing names have no plain 8.3 form");
        assert_eq!(alias, *b"AAAAAA~1T  ");
    }

    #[test]
    fn allocation_is_deterministic_for_the_same_order() {
        // ARRANGE
        let names = ["alpha-long-name.txt", "beta-long-name.txt", "ALPHA-L~1.TXT"];

        // ACT
        let first = assigned(&names);
        let second = assigned(&names);

        // ASSERT
        assert_eq!(first, second);
        assert_eq!(unique_count(&first), names.len());
    }
}
