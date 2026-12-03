//! Secure Boot firmware reader tests against a fake variable store.

mod common;

#[cfg(test)]
mod tests {
    use firmware::variable::Guid;
    use secureboot::query::{enabled, pk_present, platform_key_matches, read, setup_mode};
    use secureboot::siglist;
    use secureboot::variables::{PK, SECURE_BOOT, SETUP_MODE};

    use crate::common::Fake;

    fn x509_list(certificate: &[u8]) -> Vec<u8> {
        let size = siglist::x509_size(certificate.len()).expect("list size");
        let mut out = vec![0_u8; size];
        let owner = Guid::from_bytes([0; 16]);
        siglist::build_x509(&owner, certificate, &mut out).expect("build list");

        out
    }

    #[test]
    fn state_follows_variable_contents() {
        // ARRANGE
        let store = Fake::ready()
            .with(SECURE_BOOT, vec![1])
            .with(SETUP_MODE, vec![0])
            .with(PK, vec![1]);

        // ACT
        let state = read(&store).expect("read state");

        // ASSERT
        assert!(state.enabled, "SecureBoot=1 must report enabled");
        assert!(!state.setup_mode, "SetupMode=0 must report disabled");
        assert!(state.pk_present, "non-empty PK must report present");
    }

    #[test]
    fn enabled_is_false_for_missing_and_empty_variables() {
        // ARRANGE
        let missing = Fake::ready();
        let empty = Fake::ready().with(SECURE_BOOT, Vec::new());

        // ACT
        let missing_enabled = enabled(&missing).expect("read missing");
        let empty_enabled = enabled(&empty).expect("read empty");

        // ASSERT
        assert!(!missing_enabled, "missing SecureBoot must be disabled");
        assert!(!empty_enabled, "empty SecureBoot must be disabled");
    }

    #[test]
    fn setup_mode_falls_back_to_pk_presence() {
        // ARRANGE
        let with_pk = Fake::ready().with(PK, vec![1]);
        let without_pk = Fake::ready();

        // ACT
        let setup_with_pk = setup_mode(&with_pk).expect("read with PK");
        let setup_without_pk = setup_mode(&without_pk).expect("read without PK");

        // ASSERT
        assert!(!setup_with_pk, "a present PK means Setup Mode is off");
        assert!(setup_without_pk, "a missing PK means Setup Mode is on");
    }

    #[test]
    fn setup_mode_prefers_an_explicit_variable_over_pk_presence() {
        // ARRANGE
        let store = Fake::ready().with(SETUP_MODE, vec![1]).with(PK, vec![1]);

        // ACT
        let setup_mode = setup_mode(&store).expect("read setup mode");

        // ASSERT
        assert!(
            setup_mode,
            "an explicit SetupMode=1 must win over a present PK"
        );
    }

    #[test]
    fn setup_mode_agrees_with_pk_presence_for_empty_platform_key() {
        // ARRANGE
        let store = Fake::ready().with(PK, Vec::new());

        // ACT
        let setup_mode = setup_mode(&store).expect("read setup mode");
        let pk_present = pk_present(&store).expect("read PK presence");

        // ASSERT
        assert!(setup_mode, "a zero-length PK must report Setup Mode");
        assert!(!pk_present, "a zero-length PK must not report present");
        assert_eq!(
            setup_mode, !pk_present,
            "Setup Mode must be the negation of PK presence"
        );
    }

    #[test]
    fn pk_present_ignores_empty_payloads() {
        // ARRANGE
        let empty = Fake::ready().with(PK, Vec::new());
        let filled = Fake::ready().with(PK, vec![1]);

        // ACT
        let empty_present = pk_present(&empty).expect("read empty");
        let filled_present = pk_present(&filled).expect("read filled");

        // ASSERT
        assert!(!empty_present, "empty PK must not count as present");
        assert!(filled_present, "non-empty PK must count as present");
    }

    #[test]
    fn platform_key_matches_finds_our_x509_certificate() {
        // ARRANGE
        let certificate = b"our-x509-certificate";
        let store = Fake::ready().with(PK, x509_list(certificate));

        // ACT
        let ours = platform_key_matches(&store, certificate).expect("match our certificate");
        let foreign = platform_key_matches(&store, b"microsoft-certificate")
            .expect("match foreign certificate");

        // ASSERT
        assert!(ours, "our certificate must match the enrolled PK");
        assert!(!foreign, "another certificate must not match");
    }

    #[test]
    fn platform_key_matches_rejects_missing_and_malformed_keys() {
        // ARRANGE
        let missing = Fake::ready();
        let malformed = Fake::ready().with(PK, vec![1, 2, 3]);

        // ACT
        let missing_match = platform_key_matches(&missing, b"certificate").expect("missing PK");
        let malformed_match =
            platform_key_matches(&malformed, b"certificate").expect("malformed PK");

        // ASSERT
        assert!(!missing_match, "a missing PK must not match");
        assert!(!malformed_match, "a malformed PK must not match");
    }
}
