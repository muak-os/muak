//! TPM2 token addition and header pruning.

#[cfg(test)]
mod tests {
    use std::fs;

    use luks_seal::token::{add_to_devices, prune_device};
    use luks2::metadata::tokens::Tpm2Token;

    // Device size large enough for a LUKS2 header and its tokens.
    const DEVICE_SIZE: u64 = 16 * 1024 * 1024;

    // Mirrors the fixtures in src/token.rs; unit tests cannot reach tests/common.
    const BOOTABLE: [u8; 32] = [0x0B; 32];
    const STALE: [u8; 32] = [0x5A; 32];

    fn token(policy: &[u8]) -> Tpm2Token {
        Tpm2Token::new(&[11], &[policy.first().copied().unwrap_or(0)], policy)
    }

    fn policies_of(tokens: &[Tpm2Token]) -> Vec<[u8; 32]> {
        tokens
            .iter()
            .map(|token| {
                token
                    .policy_hash()
                    .expect("the test token should hold a policy")
            })
            .collect()
    }

    fn formatted_device() -> tempfile::NamedTempFile {
        let device = tempfile::NamedTempFile::new().expect("the temp device should be created");
        device
            .as_file()
            .set_len(DEVICE_SIZE)
            .expect("the temp device should be sized for a LUKS2 header");
        luks2::format(path_of(&device), b"passphrase", "label")
            .expect("the temp device should format");

        device
    }

    fn path_of(device: &tempfile::NamedTempFile) -> &str {
        device
            .path()
            .to_str()
            .expect("the temp device path should be UTF-8")
    }

    fn marker(token: &Tpm2Token) -> u8 {
        token
            .sealed_blob()
            .expect("the test token should seal a blob")[0]
    }

    #[test]
    fn add_to_devices_reports_the_failing_device() {
        // ARRANGE
        let devices = ["/nonexistent/muak-state", "/nonexistent/muak-ephemeral"];

        // ACT
        let message = add_to_devices(&token(&BOOTABLE), &devices)
            .expect_err("a missing device should not accept a token")
            .to_string();

        // ASSERT
        assert!(
            message.contains("Failed to add TPM2 token to /nonexistent/muak-state"),
            "message should name the failing device: {message}"
        );
    }

    #[test]
    fn add_to_devices_keeps_the_existing_token() {
        // ARRANGE
        let device = formatted_device();
        let path = path_of(&device);
        let first = token(&BOOTABLE);
        let second = token(&STALE);
        let markers = [marker(&first), marker(&second)];

        // ACT
        add_to_devices(&first, &[path]).expect("the first token should be added");
        add_to_devices(&second, &[path]).expect("the second token should be added");
        let tokens = luks2::read_tpm2_tokens(path).expect("the tokens should be readable");
        let kept: Vec<u8> = tokens.iter().map(marker).collect();

        // ASSERT
        assert_eq!(tokens.len(), 2, "both tokens should stay in the header");
        assert!(
            kept.contains(&markers[0]),
            "the existing token should survive: {kept:?}"
        );
        assert!(
            kept.contains(&markers[1]),
            "the new token should be added: {kept:?}"
        );
    }

    #[test]
    fn prune_device_drops_the_stale_token() {
        // ARRANGE
        let device = formatted_device();
        let path = path_of(&device);
        luks2::add_tpm2_token(path, &token(&STALE)).expect("the stale token should be added");
        luks2::add_tpm2_token(path, &token(&BOOTABLE)).expect("the matching token should be added");

        // ACT
        prune_device(path, &[BOOTABLE]).expect("the prune should succeed");

        // ASSERT
        let tokens = luks2::read_tpm2_tokens(path).expect("the tokens should be readable");
        assert_eq!(policies_of(&tokens), vec![BOOTABLE]);
    }

    #[test]
    fn prune_device_leaves_a_fully_matching_header_untouched() {
        // ARRANGE
        let device = formatted_device();
        let path = path_of(&device);
        luks2::add_tpm2_token(path, &token(&BOOTABLE)).expect("the first token should be added");
        luks2::add_tpm2_token(path, &token(&BOOTABLE)).expect("the second token should be added");
        let before = fs::read(path).expect("the device should be readable");

        // ACT
        prune_device(path, &[BOOTABLE]).expect("the prune should succeed");

        // ASSERT
        assert_eq!(
            fs::read(path).expect("the device should be readable"),
            before,
            "a fully matching header must not be rewritten"
        );
    }
}
