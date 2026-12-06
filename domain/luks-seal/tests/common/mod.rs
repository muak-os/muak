//! Shared TPM2 token fixtures for the integration tests.

use luks2::metadata::tokens::Tpm2Token;

/// Policy digest of an image the tests consider bootable.
pub(crate) const BOOTABLE: [u8; 32] = [0x0B; 32];

/// Policy digest of a token sealed to a long gone image.
pub(crate) const STALE: [u8; 32] = [0x5A; 32];

/// Builds a PCR#11 token carrying `policy`, sealing its first byte as a marker.
pub(crate) fn token(policy: &[u8]) -> Tpm2Token {
    Tpm2Token::new(&[11], &[policy.first().copied().unwrap_or(0)], policy)
}

/// Returns the policy digests of `tokens`.
///
/// # Panics
///
/// Panics when a token holds no decodable policy hash.
pub(crate) fn policies_of(tokens: &[Tpm2Token]) -> Vec<[u8; 32]> {
    tokens
        .iter()
        .map(|token| {
            token
                .policy_hash()
                .expect("the test token should hold a policy")
        })
        .collect()
}
