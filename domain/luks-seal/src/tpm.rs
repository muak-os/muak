//! TPM2 availability and sealing of the LUKS key.

use luks2::metadata::tokens::Tpm2Token;
use uki::measure::MeasuredSection;

use crate::error::{LuksSealError, Result};
use crate::measurement::{POLICY_PCR, sorted_sections};

/// Outcome of sealing the LUKS key.
pub enum SealResult {
    /// The key is sealed into a LUKS2 TPM2 token.
    Sealed(Tpm2Token),
    /// No TPM2 is available, so the caller writes the key to the ESP.
    EspKey,
}

/// Reports whether a TPM2 device is present.
#[must_use = "callers branch on TPM2 availability"]
pub fn available() -> bool {
    tpm2::linux::is_available(None)
}

/// Seals `key` to the TPM2 policy of `sections`, or reports that the ESP key file is needed.
///
/// # Errors
///
/// Returns [`LuksSealError::Seal`] when the TPM2 refuses the seal and [`LuksSealError::Serialize`]
/// when the sealed blob does not fit its wire encoding.
pub fn seal(key: &[u8], sections: &[MeasuredSection]) -> Result<SealResult> {
    seal_with(key, sections, available())
}

fn seal_with(key: &[u8], sections: &[MeasuredSection], available: bool) -> Result<SealResult> {
    if !available {
        return Ok(SealResult::EspKey);
    }

    let sections = sorted_sections(sections);
    let expected_pcr = tpm2::pcr::predict_pcr11(&sections);
    let sealed = tpm2::linux::seal(key, &expected_pcr).map_err(LuksSealError::Seal)?;
    let mut wire = [0_u8; tpm2::blob::Sealed::MAX_SERIALIZED_SIZE];
    let wire = sealed
        .blob
        .serialize_into(&mut wire)
        .map_err(LuksSealError::Serialize)?;

    Ok(SealResult::Sealed(Tpm2Token::new(
        &[POLICY_PCR],
        wire,
        &sealed.policy_digest,
    )))
}

#[cfg(test)]
mod tests {
    use uki::measure::MeasuredSection;

    use super::*;

    #[test]
    fn seal_with_reports_esp_key_when_no_tpm() {
        // ARRANGE
        let key = [0x42_u8; luks2::key::VOLUME_KEY_SIZE];
        let sections: [MeasuredSection; 0] = [];

        // ACT
        let result = seal_with(&key, &sections, false);

        // ASSERT
        assert!(
            matches!(result, Ok(SealResult::EspKey)),
            "no TPM2 must fall back to the ESP key file"
        );
    }
}
