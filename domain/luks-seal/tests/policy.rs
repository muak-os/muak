//! TPM2 token retention against the bootable policies.

#[cfg(test)]
mod common;

#[cfg(test)]
mod tests {
    use luks_seal::token::retain;

    use crate::common::{BOOTABLE, STALE, policies_of, token};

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
