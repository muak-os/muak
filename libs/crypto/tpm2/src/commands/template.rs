//! TPM2 command template and payload writers.

use crate::buffer::{Encoder, u16_len};
use crate::error::{Result, Tpm2Error};

const TPM2_ALG_SHA256: u16 = 0x000B;
const TPM2_ALG_KEYEDHASH: u16 = 0x0008;
const TPM2_ALG_NULL: u16 = 0x0010;
const SRK: [u8; 24] = [
    0x00, 0x23, 0x00, 0x0B, 0x00, 0x03, 0x04, 0x72, 0x00, 0x00, 0x00, 0x06, 0x00, 0x80, 0x00, 0x43,
    0x00, 0x10, 0x00, 0x03, 0x00, 0x10, 0x00, 0x00,
];

/// Writes a `TPM2B_SENSITIVE_CREATE` structure with the given user auth and data.
pub(crate) fn write_sensitive_create(
    encoder: &mut Encoder,
    user_auth: &[u8],
    data: &[u8],
) -> Result<()> {
    let inner_size = checked_sum(&[2, user_auth.len(), 2, data.len()])?;
    encoder.write_u16(u16_len(inner_size)?)?;
    encoder.write_u16(u16_len(user_auth.len())?)?;
    encoder.write_bytes(user_auth)?;
    encoder.write_u16(u16_len(data.len())?)?;
    encoder.write_bytes(data)
}

/// Writes a `TPM2B_PUBLIC` template for the Storage Root Key (SRK).
pub(crate) fn write_srk(encoder: &mut Encoder) -> Result<()> {
    encoder.write_u16(u16::try_from(SRK.len()).ok().unwrap_or(0))?;
    encoder.write_bytes(&SRK)
}

/// Writes a `TPM2B_PUBLIC` template for a sealed object with the given policy digest.
pub(crate) fn write_seal(encoder: &mut Encoder, policy_digest: &[u8]) -> Result<()> {
    let template_len =
        14_usize
            .checked_add(policy_digest.len())
            .ok_or(Tpm2Error::BufferTooLarge {
                actual: policy_digest.len(),
                max: usize::MAX.saturating_sub(14),
            })?;
    encoder.write_u16(u16_len(template_len)?)?;
    encoder.write_u16(TPM2_ALG_KEYEDHASH)?;
    encoder.write_u16(TPM2_ALG_SHA256)?;
    encoder.write_u32(0x0000_0012)?;
    encoder.write_u16(u16_len(policy_digest.len())?)?;
    encoder.write_bytes(policy_digest)?;
    encoder.write_u16(TPM2_ALG_NULL)?;
    encoder.write_u16(0)
}

fn checked_sum(values: &[usize]) -> Result<usize> {
    values.iter().try_fold(0_usize, |total, value| {
        total.checked_add(*value).ok_or(Tpm2Error::BufferTooLarge {
            actual: total,
            max: usize::MAX.saturating_sub(*value),
        })
    })
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn helper_builders_match_expected_wire_format() {
        // ARRANGE
        let policy = [0xAA; 32];
        let mut sensitive_command = Encoder::new(0, 0);
        let mut srk_command = Encoder::new(0, 0);
        let mut seal_command = Encoder::new(0, 0);

        // ACT
        let sensitive_result = write_sensitive_create(&mut sensitive_command, &[1, 2], &[3, 4, 5]);
        let srk_result = write_srk(&mut srk_command);
        let seal_result = write_seal(&mut seal_command, &policy);
        let sensitive = sensitive_command.finalize();
        let srk = srk_command.finalize();
        let seal = seal_command.finalize();

        // ASSERT
        assert!(sensitive_result.is_ok(), "sensitive writer should succeed");
        assert!(srk_result.is_ok(), "SRK template writer should succeed");
        assert!(seal_result.is_ok(), "seal template writer should succeed");
        assert!(sensitive.is_ok(), "sensitive area should build");
        assert!(seal.is_ok(), "seal template should build");
        let sensitive = sensitive.ok().unwrap_or_default();
        let srk = srk.ok().unwrap_or_default();
        let seal = seal.ok().unwrap_or_default();
        assert_eq!(
            sensitive.get(10..12),
            Some(9_u16.to_be_bytes().as_slice()),
            "inner size should match"
        );
        assert_eq!(
            srk.get(10..12),
            Some(24_u16.to_be_bytes().as_slice()),
            "SRK TPM2B size should match payload"
        );
        assert_eq!(
            srk.get(12..),
            Some(SRK.as_slice()),
            "SRK template should match"
        );
        assert_eq!(
            seal.get(10..12),
            Some(46_u16.to_be_bytes().as_slice()),
            "seal TPM2B size should match payload"
        );
        assert_eq!(
            seal.len(),
            58,
            "seal template command should include policy digest"
        );
    }

    #[test]
    fn sensitive_create_rejects_oversized_data() {
        // ARRANGE
        let oversized = vec![0_u8; usize::from(u16::MAX)];
        let mut command = Encoder::new(0, 0);

        // ACT
        let result = write_sensitive_create(&mut command, &[1], &oversized);

        // ASSERT
        assert!(result.is_err(), "oversized sensitive area should fail");
    }

    #[test]
    fn seal_rejects_oversized_policy() {
        // ARRANGE
        let oversized = vec![0_u8; usize::from(u16::MAX) + 1];
        let mut command = Encoder::new(0, 0);

        // ACT
        let result = write_seal(&mut command, &oversized);

        // ASSERT
        assert!(result.is_err(), "oversized policy digest should fail");
    }
}
