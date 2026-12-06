//! TPM2 policy digests over measured UKI sections.

use uki::measure::MeasuredSection;
use uki::section::canonical_rank;

/// PCR that the Muak policy seals against.
pub(crate) const POLICY_PCR: u32 = 11;

/// Computes the TPM2 policy digest that an image measuring `sections` seals against.
#[must_use = "the policy digest identifies the sealed image"]
pub fn expected_policy(sections: &[MeasuredSection]) -> [u8; 32] {
    tpm2::pcr::policy_digest(&sorted_sections(sections))
}

/// Returns the measured sections in canonical UKI order.
pub(crate) fn sorted_sections(sections: &[MeasuredSection]) -> Vec<(&str, &[u8; 32])> {
    let mut sorted: Vec<(&str, &[u8; 32])> = sections
        .iter()
        .map(|section| (section.name, &section.hash))
        .collect();
    sorted.sort_by_key(|&(name, _hash)| canonical_rank(name));

    sorted
}

#[cfg(test)]
mod tests {
    use uki::measure::MeasuredSection;

    use super::*;

    #[test]
    fn expected_policy_sorts_the_sections_canonically() {
        // ARRANGE
        let cmdline_hash = [0x11_u8; 32];
        let kernel_hash = [0x22_u8; 32];
        let out_of_order = [
            MeasuredSection {
                name: uki::section::KERNEL,
                hash: kernel_hash,
            },
            MeasuredSection {
                name: uki::section::CMDLINE,
                hash: cmdline_hash,
            },
        ];
        let canonical: [(&str, &[u8; 32]); 2] = [
            (uki::section::CMDLINE, &cmdline_hash),
            (uki::section::KERNEL, &kernel_hash),
        ];

        // ACT
        let policy = expected_policy(&out_of_order);

        // ASSERT
        assert_eq!(policy, tpm2::pcr::policy_digest(&canonical));
    }
}
