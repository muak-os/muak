//! LUKS2 TPM2 token retention and pruning.

use luks2::metadata::tokens::Tpm2Token;

use crate::error::{LuksSealError, Result};
use crate::measurement::POLICY_PCR;

/// Hash algorithm that the Muak policy seals with.
const POLICY_HASH: &str = "sha256";

/// Adds `token` to each device header, keeping every existing token.
///
/// # Errors
///
/// Returns [`LuksSealError::AddToken`] for the first device that rejects the token.
pub fn add_to_devices(token: &Tpm2Token, devices: &[&str]) -> Result<()> {
    for device in devices {
        luks2::add_tpm2_token(device, token).map_err(|source| LuksSealError::AddToken {
            device: (*device).to_owned(),
            source,
        })?;
    }

    Ok(())
}

/// Drops the tokens of `device` that no image bootable from `policies` can unseal.
///
/// # Errors
///
/// Returns [`LuksSealError::ReadTokens`] when the header cannot be read and
/// [`LuksSealError::WriteTokens`] when the pruned set cannot be written back.
pub fn prune_device(device: &str, policies: &[[u8; 32]]) -> Result<()> {
    let tokens = luks2::read_tpm2_tokens(device).map_err(|source| LuksSealError::ReadTokens {
        device: device.to_owned(),
        source,
    })?;
    let total = tokens.len();

    let Some(kept) = retain(tokens, policies) else {
        return Ok(());
    };
    let kept_count = kept.len();

    luks2::set_tpm2_tokens(device, &kept).map_err(|source| LuksSealError::WriteTokens {
        device: device.to_owned(),
        source,
    })?;

    let dropped = total.saturating_sub(kept_count);
    kmsg::info!("Pruned {dropped} stale TPM2 tokens from {device}, {kept_count} kept");

    Ok(())
}

/// Keeps the tokens that a policy can unseal, and `None` when every token survives.
#[must_use = "the caller rewrites the header only when the set changed"]
pub fn retain(tokens: Vec<Tpm2Token>, policies: &[[u8; 32]]) -> Option<Vec<Tpm2Token>> {
    let total = tokens.len();
    let mut kept: Vec<Tpm2Token> = Vec::with_capacity(total);
    let mut first_stale: Option<Tpm2Token> = None;

    for token in tokens {
        if matches_a_policy(&token, policies) {
            kept.push(token);
            continue;
        }
        if first_stale.is_none() {
            first_stale = Some(token);
        }
    }

    if kept.len() == total {
        return None;
    }
    if kept.is_empty() {
        let token = first_stale?;
        kmsg::warn!("Keeping the first TPM2 token: no token matches a bootable image");
        kept.push(token);
    }

    Some(kept)
}

fn matches_a_policy(token: &Tpm2Token, policies: &[[u8; 32]]) -> bool {
    if token.tpm2_pcrs.as_slice() != [POLICY_PCR] || token.tpm2_hash_alg != POLICY_HASH {
        kmsg::warn!(
            "Keeping a TPM2 token sealed to PCRs {:?} with {}, which is not PCR#11 with sha256",
            token.tpm2_pcrs,
            token.tpm2_hash_alg
        );
        return true;
    }

    match token.policy_hash() {
        Ok(policy) => policies.contains(&policy),
        Err(error) => {
            kmsg::warn!("Keeping a TPM2 token with an undecodable policy hash: {error}");
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Mirrors the fixtures in tests/tokens.rs; unit tests cannot reach tests/common.
    const BOOTABLE: [u8; 32] = [0x0B; 32];
    const STALE: [u8; 32] = [0x5A; 32];

    fn token(policy: &[u8]) -> Tpm2Token {
        Tpm2Token::new(
            &[POLICY_PCR],
            &[policy.first().copied().unwrap_or(0)],
            policy,
        )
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

    #[test]
    fn retain_returns_none_for_an_empty_set() {
        // ARRANGE
        let tokens = Vec::new();

        // ACT
        let kept = retain(tokens, &[]);

        // ASSERT
        assert!(kept.is_none(), "an empty set must not be rewritten");
    }

    #[test]
    fn retain_reports_an_unchanged_set() {
        // ARRANGE
        let tokens = vec![token(&BOOTABLE), token(&BOOTABLE)];

        // ACT
        let kept = retain(tokens, &[BOOTABLE]);

        // ASSERT
        assert!(kept.is_none(), "a fully matching set must not be rewritten");
    }

    #[test]
    fn retain_keeps_the_first_token_when_every_token_is_stale() {
        // ARRANGE
        let tokens = vec![token(&[0x51; 32]), token(&STALE)];

        // ACT
        let kept = retain(tokens, &[BOOTABLE]).expect("stale tokens should be dropped");

        // ASSERT
        assert_eq!(
            policies_of(&kept),
            vec![[0x51; 32]],
            "exactly the first token must survive: {kept:?}"
        );
    }

    #[test]
    fn retain_keeps_the_matching_tokens() {
        // ARRANGE
        let tokens = vec![token(&STALE), token(&BOOTABLE)];

        // ACT
        let kept = retain(tokens, &[BOOTABLE, [0x01; 32]]).expect("a stale token is dropped");

        // ASSERT
        assert_eq!(policies_of(&kept), vec![BOOTABLE]);
    }

    #[test]
    fn retain_keeps_a_token_with_an_undecodable_policy() {
        // ARRANGE
        let mut undecodable = token(&STALE);
        undecodable.tpm2_policy_hash = String::from("not base64!!");
        let tokens = vec![undecodable, token(&STALE)];

        // ACT
        let kept = retain(tokens, &[BOOTABLE]).expect("the stale token is dropped");

        // ASSERT
        assert_eq!(
            kept.len(),
            1,
            "only the stale token should be dropped: {kept:?}"
        );
        assert!(
            kept[0].policy_hash().is_err(),
            "the undecodable token stays"
        );
    }

    #[test]
    fn retain_keeps_a_token_bound_to_other_pcrs_or_hash() {
        // ARRANGE
        let mut other_pcrs = token(&STALE);
        other_pcrs.tpm2_pcrs = vec![11, 12];
        let mut other_hash = token(&STALE);
        other_hash.tpm2_hash_alg = String::from("sha1");
        let tokens = vec![token(&STALE), other_pcrs, other_hash];

        // ACT
        let kept = retain(tokens, &[BOOTABLE]).expect("the plainly stale token is dropped");

        // ASSERT
        assert_eq!(
            kept.len(),
            2,
            "only the plainly stale token should be dropped: {kept:?}"
        );
        assert_eq!(kept[0].tpm2_pcrs, vec![11, 12]);
        assert_eq!(kept[1].tpm2_hash_alg, "sha1");
    }
}
