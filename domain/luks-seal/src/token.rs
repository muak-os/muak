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
///
/// Tokens bound to other PCRs or another hash algorithm are kept as is, as are
/// tokens whose policy hash does not decode.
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
