//! EFI signature list queries and encoding.

mod matcher;

use firmware::variable::Guid;
use matcher::Phase;

/// Size of an EFI signature list header in bytes.
pub const HEADER_SIZE: usize = 28;

/// Size of an EFI signature data header in bytes.
pub const DATA_HEADER_SIZE: usize = 16;

/// X.509 certificate signature type GUID.
pub const X509_GUID: Guid = Guid::from_bytes([
    0xa1, 0x59, 0xc0, 0xa5, 0xe4, 0x94, 0xa7, 0x4a, 0x87, 0xb5, 0xab, 0x15, 0x5c, 0x2b, 0xf0, 0x72,
]);

// Size of the fixed part of a certificate signature list.
const BASE_SIZE: usize = HEADER_SIZE + DATA_HEADER_SIZE;

// Header sizes as absolute stream offsets, mirroring the public byte sizes.
const HEADER_OFFSET: u64 = 28;
const DATA_HEADER_OFFSET: u64 = 16;

// Largest signature list size the EFI `u32` size fields can express.
const MAX_SIZE: usize = 0xffff_ffff;

/// Streaming matcher for an X.509 certificate inside an EFI signature database.
pub struct Matcher<'a> {
    certificate: &'a [u8],
    phase: Phase,
    offset: u64,
    header: [u8; HEADER_SIZE],
    filled: usize,
    matched: bool,
    list_match: bool,
}

impl<'a> Matcher<'a> {
    /// Creates a matcher for `certificate`.
    #[must_use = "the matcher must be fed and queried"]
    pub const fn new(certificate: &'a [u8]) -> Self {
        Self {
            certificate,
            phase: Phase::Header,
            offset: 0,
            header: [0; HEADER_SIZE],
            filled: 0,
            matched: false,
            list_match: false,
        }
    }

    /// Feeds the next chunk of the signature database.
    pub fn feed(&mut self, chunk: &[u8]) {
        for &byte in chunk {
            self.step(byte);
        }
    }

    /// Returns whether the whole certificate has been matched.
    #[must_use = "callers must branch on whether the key is enrolled"]
    pub const fn matched(&self) -> bool {
        self.matched
    }
}

/// Returns whether `data` contains an X.509 signature list with `certificate`.
#[must_use = "callers must branch on whether the key is enrolled"]
pub fn contains_x509(data: &[u8], certificate: &[u8]) -> bool {
    let mut matcher = Matcher::new(certificate);
    matcher.feed(data);

    matcher.matched()
}

/// Returns the size of the signature list holding `certificate`, if it fits.
#[must_use = "callers need the size to allocate the list"]
pub const fn x509_size(certificate_len: usize) -> Option<usize> {
    let Some(size) = certificate_len.checked_add(BASE_SIZE) else {
        return None;
    };

    if size > MAX_SIZE {
        return None;
    }

    Some(size)
}

/// Writes an `EFI_SIGNATURE_LIST` holding a single X.509 certificate to `out`.
///
/// Returns the written length, or `None` when `out` is too small.
pub fn build_x509(owner: &Guid, certificate: &[u8], out: &mut [u8]) -> Option<usize> {
    let size = x509_size(certificate.len())?;
    let signature_size = u32::try_from(DATA_HEADER_SIZE.checked_add(certificate.len())?).ok()?;
    let list_size = u32::try_from(size).ok()?;
    let target = out.get_mut(..size)?;
    let mut header = [0_u8; HEADER_SIZE];

    header.get_mut(..16)?.copy_from_slice(&X509_GUID.to_bytes());
    header
        .get_mut(16..20)?
        .copy_from_slice(&list_size.to_le_bytes());
    header
        .get_mut(24..28)?
        .copy_from_slice(&signature_size.to_le_bytes());
    target.get_mut(..HEADER_SIZE)?.copy_from_slice(&header);
    target
        .get_mut(HEADER_SIZE..BASE_SIZE)?
        .copy_from_slice(&owner.to_bytes());
    target.get_mut(BASE_SIZE..)?.copy_from_slice(certificate);

    Some(size)
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    const OWNER: Guid = Guid::from_bytes([0; 16]);
    const CERTIFICATE: &[u8] = b"our-x509-certificate";
    const FOREIGN: &[u8] = b"foreign-x509-certificate";

    fn list(certificate: &[u8]) -> Vec<u8> {
        let mut out = vec![0_u8; x509_size(certificate.len()).expect("list size")];
        let size = build_x509(&OWNER, certificate, &mut out).expect("build list");
        out.truncate(size);

        out
    }

    // Builds an X.509 list holding one signature per certificate, all equal sized.
    fn multi_signature(certificates: &[&[u8]]) -> Vec<u8> {
        let signature_size = certificates
            .first()
            .map_or(DATA_HEADER_SIZE, |certificate| {
                DATA_HEADER_SIZE.saturating_add(certificate.len())
            });
        let list_size = certificates
            .len()
            .saturating_mul(signature_size)
            .saturating_add(HEADER_SIZE);
        let mut list = Vec::new();
        list.extend_from_slice(&X509_GUID.to_bytes());
        list.extend_from_slice(&u32::try_from(list_size).expect("list size").to_le_bytes());
        list.extend_from_slice(&0_u32.to_le_bytes());
        list.extend_from_slice(
            &u32::try_from(signature_size)
                .expect("signature size")
                .to_le_bytes(),
        );
        for certificate in certificates {
            list.extend_from_slice(&[0_u8; DATA_HEADER_SIZE]);
            list.extend_from_slice(certificate);
        }

        list
    }

    fn foreign_list() -> Vec<u8> {
        let mut list = vec![0_u8; BASE_SIZE.saturating_add(4)];
        let size = u32::try_from(list.len()).expect("list size");
        list.get_mut(16..20)
            .expect("list size bytes")
            .copy_from_slice(&size.to_le_bytes());

        list
    }

    #[test]
    fn matches_a_certificate_in_a_single_list() {
        // ARRANGE
        let database = list(CERTIFICATE);

        // ACT
        let found = contains_x509(&database, CERTIFICATE);
        let other = contains_x509(&database, FOREIGN);
        let empty = contains_x509(&database, b"");

        // ASSERT
        assert!(found, "the enrolled certificate must be found");
        assert!(!other, "a different certificate must not match");
        assert!(!empty, "an empty certificate must not match");
    }

    #[test]
    fn matches_a_certificate_in_the_second_list() {
        // ARRANGE
        let mut database = list(FOREIGN);
        database.extend_from_slice(&list(CERTIFICATE));

        // ACT
        let found = contains_x509(&database, CERTIFICATE);

        // ASSERT
        assert!(found, "the second list must be searched");
    }

    #[test]
    fn matches_a_certificate_in_the_second_signature() {
        // ARRANGE
        let first = b"first-x509-cert";
        let second = b"alias-x509-cert";
        let database = multi_signature(&[first, second]);

        // ACT
        let found = contains_x509(&database, second);

        // ASSERT
        assert!(found, "the second signature must be searched");
    }

    #[test]
    fn skips_non_x509_lists() {
        // ARRANGE
        let mut database = foreign_list();
        database.extend_from_slice(&list(CERTIFICATE));

        // ACT
        let found = contains_x509(&database, CERTIFICATE);

        // ASSERT
        assert!(found, "a non-X509 list must be skipped, not fatal");
    }

    #[test]
    fn rejects_malformed_lists() {
        // ARRANGE
        let truncated = vec![0_u8; HEADER_SIZE - 1];
        let mut small = vec![0_u8; HEADER_SIZE];
        small
            .get_mut(16..20)
            .expect("list size bytes")
            .copy_from_slice(&27_u32.to_le_bytes());
        let mut short_signature = list(CERTIFICATE);
        short_signature
            .get_mut(24..28)
            .expect("signature size bytes")
            .copy_from_slice(&8_u32.to_le_bytes());

        // ACT
        let truncated_found = contains_x509(&truncated, CERTIFICATE);
        let small_found = contains_x509(&small, CERTIFICATE);
        let short_found = contains_x509(&short_signature, CERTIFICATE);

        // ASSERT
        assert!(!truncated_found, "a truncated header must not match");
        assert!(
            !small_found,
            "a list smaller than its header must not match"
        );
        assert!(
            !short_found,
            "a signature shorter than its header must not match"
        );
    }

    #[test]
    fn rejects_a_certificate_longer_than_the_signature_data() {
        // ARRANGE
        let database = list(b"short");

        // ACT
        let found = contains_x509(&database, CERTIFICATE);

        // ASSERT
        assert!(!found, "a certificate longer than the data must not match");
    }

    #[test]
    fn rejects_a_trailing_record_that_overruns_its_list() {
        // ARRANGE
        let certificate = b"ab";
        let mut database = vec![0_u8; 48];
        database
            .get_mut(..16)
            .expect("signature type bytes")
            .copy_from_slice(&X509_GUID.to_bytes());
        database
            .get_mut(16..20)
            .expect("list size bytes")
            .copy_from_slice(&48_u32.to_le_bytes());
        database
            .get_mut(24..28)
            .expect("signature size bytes")
            .copy_from_slice(&26_u32.to_le_bytes());
        database
            .get_mut(44..46)
            .expect("certificate bytes")
            .copy_from_slice(certificate);

        // ACT
        let found = contains_x509(&database, certificate);

        // ASSERT
        assert!(!found, "a record that overruns its list must not match");
        assert!(!bytewise_matches(&database, certificate));
    }

    #[test]
    fn rejects_a_truncated_list_even_when_the_certificate_is_present() {
        // ARRANGE
        let certificate = b"ab";
        let mut database = vec![0_u8; 60];
        database
            .get_mut(..16)
            .expect("signature type bytes")
            .copy_from_slice(&X509_GUID.to_bytes());
        database
            .get_mut(16..20)
            .expect("list size bytes")
            .copy_from_slice(&100_u32.to_le_bytes());
        database
            .get_mut(24..28)
            .expect("signature size bytes")
            .copy_from_slice(&26_u32.to_le_bytes());
        database
            .get_mut(44..46)
            .expect("certificate bytes")
            .copy_from_slice(certificate);

        // ACT
        let found = contains_x509(&database, certificate);

        // ASSERT
        assert!(!found, "a truncated list must not match");
        assert!(!bytewise_matches(&database, certificate));
    }

    fn bytewise_matches(database: &[u8], certificate: &[u8]) -> bool {
        let mut matcher = Matcher::new(certificate);
        for &byte in database {
            matcher.feed(&[byte]);
        }

        matcher.matched()
    }

    #[test]
    fn chunk_splits_agree_with_whole_slice_feeding() {
        // ARRANGE
        let certificate = b"alias-x509-cert";
        let mut containing = list(FOREIGN);
        containing.extend_from_slice(&multi_signature(&[b"first-x509-cert", certificate]));
        let mut missing = list(FOREIGN);
        missing.extend_from_slice(&foreign_list());

        // ACT & ASSERT
        assert_chunks_agree(&containing, certificate);
        assert_chunks_agree(&missing, certificate);
    }

    fn assert_chunks_agree(database: &[u8], certificate: &[u8]) {
        let expected = contains_x509(database, certificate);

        let mut whole = Matcher::new(certificate);
        whole.feed(database);
        assert_eq!(whole.matched(), expected, "the whole slice must agree");

        let mut bytes = Matcher::new(certificate);
        for &byte in database {
            bytes.feed(&[byte]);
        }
        assert_eq!(bytes.matched(), expected, "byte by byte must agree");

        for index in 0..=database.len() {
            let (head, tail) = database.split_at(index);
            let mut split = Matcher::new(certificate);
            split.feed(head);
            split.feed(tail);
            assert_eq!(split.matched(), expected, "splitting at {index} must agree");
        }
    }

    #[test]
    fn build_x509_writes_the_expected_layout() {
        // ARRANGE
        let mut out = [0_u8; 64];

        // ACT
        let size = build_x509(&OWNER, CERTIFICATE, &mut out);

        // ASSERT
        let size = size.expect("the buffer is large enough");
        assert_eq!(
            size,
            x509_size(CERTIFICATE.len()).expect("list size"),
            "the written length must be the list size"
        );
        assert_eq!(
            out.get(..16).expect("signature type bytes"),
            X509_GUID.to_bytes(),
            "the list must start with the X509 signature type"
        );
        assert_eq!(
            out.get(16..20)
                .and_then(|bytes| bytes.try_into().ok())
                .map(u32::from_le_bytes),
            Some(u32::try_from(size).expect("list size")),
            "the list size must follow the signature type"
        );
        assert_eq!(
            out.get(20..24),
            Some([0_u8; 4].as_slice()),
            "the list header size must be zero"
        );
        assert_eq!(
            out.get(24..28)
                .and_then(|bytes| bytes.try_into().ok())
                .map(u32::from_le_bytes),
            Some(u32::try_from(DATA_HEADER_SIZE + CERTIFICATE.len()).expect("signature size")),
            "the signature size must cover the data header and certificate"
        );
        assert_eq!(
            out.get(28..44).expect("owner bytes"),
            OWNER.to_bytes(),
            "the owner GUID must follow the list header"
        );
        assert_eq!(
            out.get(44..size).expect("certificate bytes"),
            CERTIFICATE,
            "the certificate must follow the owner"
        );
    }

    #[test]
    fn build_x509_rejects_a_small_buffer() {
        // ARRANGE
        let mut out = [0_u8; 8];

        // ACT
        let size = build_x509(&OWNER, CERTIFICATE, &mut out);

        // ASSERT
        assert!(size.is_none(), "a small buffer must be rejected");
    }

    #[test]
    fn x509_size_rejects_overflow() {
        // ARRANGE & ACT
        let overflow = x509_size(usize::MAX);

        // ASSERT
        assert!(overflow.is_none(), "an oversized certificate must be None");
    }

    #[test]
    fn sizes_stay_in_sync_with_their_offset_forms() {
        // ARRANGE & ACT
        let header = usize::try_from(HEADER_OFFSET).expect("header offset");
        let data_header = usize::try_from(DATA_HEADER_OFFSET).expect("data header offset");

        // ASSERT
        assert_eq!(header, HEADER_SIZE, "header offset must match its size");
        assert_eq!(
            data_header, DATA_HEADER_SIZE,
            "data header offset must match its size"
        );
    }
}
