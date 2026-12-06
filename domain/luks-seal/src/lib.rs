//! LUKS key sealing, TPM2 token policy, and key resolution for Muak.
//!
//! Device discovery, ESP mounting, and filesystem paths stay in the callers.

#![warn(missing_docs)]

pub mod error;
pub mod key;
pub mod measurement;
pub mod token;
pub mod tpm;

use luks2::key::Passphrase;

/// LUKS key resolved for a boot or an update.
pub enum LuksKey {
    /// Key unsealed from a LUKS2 TPM2 token.
    Tpm(Passphrase),
    /// Plaintext key read from the ESP key file, only produced when no TPM2 is available.
    Esp(Passphrase),
}

impl LuksKey {
    /// Returns the resolved key bytes.
    #[must_use = "the passphrase is the resolved LUKS key"]
    pub fn into_passphrase(self) -> Passphrase {
        match self {
            Self::Tpm(key) | Self::Esp(key) => key,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(marker: u8) -> Passphrase {
        luks2::key::from_raw(vec![marker; luks2::key::VOLUME_KEY_SIZE])
            .expect("the test key should have the volume key length")
    }

    #[test]
    fn into_passphrase_returns_the_inner_key() {
        // ARRANGE
        let expected = key(3);

        // ACT
        let resolved = LuksKey::Tpm(key(3));

        // ASSERT
        assert_eq!(resolved.into_passphrase().as_slice(), expected.as_slice());
    }
}
