//! LUKS key resolution and unsealing from TPM2 tokens.

use luks2::key::Passphrase;
use luks2::metadata::tokens::Tpm2Token;
use zeroize::Zeroizing;

use crate::error::{LuksSealError, Result};
use crate::{LuksKey, tpm};

/// Resolves the LUKS key: a TPM2 token when a TPM2 is available, the ESP key file otherwise.
///
/// `esp_key` runs only when no TPM2 is available, so callers keep owning the ESP.
///
/// # Errors
///
/// Returns [`LuksSealError::MissingEspKey`] when no TPM2 is available and `esp_key`
/// yields no key, [`LuksSealError::MissingState`] when the TPM2 is available without
/// a STATE device, and the [`unseal`] failures otherwise.
pub fn resolve<F>(state_device: Option<&str>, esp_key: F) -> Result<LuksKey>
where
    F: FnOnce() -> Option<Passphrase>,
{
    resolve_with(state_device, tpm::available(), esp_key)
}

/// Reads the TPM2 tokens of `device` and unseals the first one that succeeds.
///
/// # Errors
///
/// Returns [`LuksSealError::ReadTokens`] when the header cannot be read,
/// [`LuksSealError::NoToken`] when it holds no TPM2 token, and
/// [`LuksSealError::UnsealFailed`] when every token fails.
pub fn unseal(device: &str) -> Result<Passphrase> {
    let tokens = luks2::read_tpm2_tokens(device).map_err(|source| LuksSealError::ReadTokens {
        device: device.to_owned(),
        source,
    })?;

    unseal_tokens(&tokens)
}

/// Unseals the first of `tokens` that yields a key.
///
/// # Errors
///
/// Returns [`LuksSealError::NoToken`] when `tokens` is empty and
/// [`LuksSealError::UnsealFailed`] when every token fails.
pub fn unseal_tokens(tokens: &[Tpm2Token]) -> Result<Passphrase> {
    unseal_tokens_with(tokens, unseal_token)
}

fn resolve_with<F>(state_device: Option<&str>, available: bool, esp_key: F) -> Result<LuksKey>
where
    F: FnOnce() -> Option<Passphrase>,
{
    if !available {
        return esp_key()
            .map(LuksKey::Esp)
            .ok_or(LuksSealError::MissingEspKey);
    }

    unseal(state_device.ok_or(LuksSealError::MissingState)?).map(LuksKey::Tpm)
}

fn unseal_tokens_with(
    tokens: &[Tpm2Token],
    unseal: impl Fn(&Tpm2Token) -> Result<Passphrase>,
) -> Result<Passphrase> {
    let mut last_error = None;

    for (index, token) in tokens.iter().enumerate() {
        match unseal(token) {
            Ok(key) => {
                kmsg::info!("LUKS key unsealed from TPM2");
                return Ok(key);
            }
            Err(error) => {
                kmsg::info!(
                    "TPM2 token {} failed to unseal: {}",
                    index.saturating_add(1),
                    describe(&error)
                );
                last_error = Some(error);
            }
        }
    }

    let attempted = tokens.len();
    match last_error {
        Some(error) => Err(LuksSealError::UnsealFailed {
            attempted,
            reason: describe(&error),
        }),
        None => Err(LuksSealError::NoToken),
    }
}

fn describe(error: &LuksSealError) -> String {
    let mut message = error.to_string();
    let mut source = core::error::Error::source(error);
    while let Some(error) = source {
        message.push_str(": ");
        message.push_str(&error.to_string());
        source = error.source();
    }
    message
}

fn unseal_token(token: &Tpm2Token) -> Result<Passphrase> {
    let blob_bytes = token.sealed_blob().map_err(LuksSealError::DecodeBlob)?;
    let blob = tpm2::blob::Sealed::deserialize(&blob_bytes).map_err(LuksSealError::Deserialize)?;
    let mut out = Zeroizing::new([0_u8; luks2::key::VOLUME_KEY_SIZE]);
    let key = tpm2::linux::unseal(&blob, &mut out[..]).map_err(LuksSealError::Unseal)?;

    luks2::key::from_raw(key.to_vec()).map_err(LuksSealError::InvalidKey)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(marker: u8) -> Tpm2Token {
        Tpm2Token::new(&[11], &[marker], &[0_u8; 32])
    }

    fn key(marker: u8) -> Passphrase {
        luks2::key::from_raw(vec![marker; luks2::key::VOLUME_KEY_SIZE])
            .expect("the test key should have the volume key length")
    }

    fn marker(token: &Tpm2Token) -> u8 {
        token
            .sealed_blob()
            .expect("the test token should seal a blob")[0]
    }

    fn stale() -> LuksSealError {
        LuksSealError::Unseal(tpm2::error::Tpm2Error::DeviceNotFound)
    }

    // Fails on the first marker and unseals every other marker into its own key.
    fn stale_first(token: &Tpm2Token) -> Result<Passphrase> {
        let marker = marker(token);

        if marker == 1 {
            return Err(stale());
        }

        Ok(key(marker))
    }

    #[test]
    fn unseal_tokens_returns_the_first_token_key() {
        // ARRANGE
        let tokens = [token(1), token(2)];

        // ACT
        let result = unseal_tokens_with(&tokens, |token: &Tpm2Token| -> Result<Passphrase> {
            Ok(key(marker(token)))
        });

        // ASSERT
        assert_eq!(
            result.expect("the first token should unseal").as_slice(),
            key(1).as_slice()
        );
    }

    #[test]
    fn unseal_tokens_continues_after_a_failing_token() {
        // ARRANGE
        let tokens = [token(1), token(2)];

        // ACT
        let result = unseal_tokens_with(&tokens, stale_first);

        // ASSERT
        assert_eq!(
            result.expect("the second token should unseal").as_slice(),
            key(2).as_slice()
        );
    }

    #[test]
    fn unseal_tokens_fails_when_every_token_fails() {
        // ARRANGE
        let tokens = [token(1), token(2)];

        // ACT
        let message = unseal_tokens_with(&tokens, |_token: &Tpm2Token| -> Result<Passphrase> {
            Err(stale())
        })
        .expect_err("no token should unseal")
        .to_string();

        // ASSERT
        assert!(
            message.contains("TPM2 unseal failed"),
            "message should stay greppable: {message}"
        );
        assert!(
            message.contains("2 tokens tried"),
            "message should name the token count: {message}"
        );
        assert!(
            message.contains("TPM2 device not found"),
            "message should preserve the TPM2 cause: {message}"
        );
    }

    #[test]
    fn unseal_tokens_rejects_an_empty_set() {
        // ARRANGE
        let tokens: [Tpm2Token; 0] = [];

        // ACT
        let message = unseal_tokens_with(&tokens, |_token: &Tpm2Token| -> Result<Passphrase> {
            panic!("an empty set must not reach the unseal")
        })
        .expect_err("no token should unseal")
        .to_string();

        // ASSERT
        assert!(
            message.contains("TPM2 unseal failed: no TPM2 token in the LUKS2 header"),
            "message should name the missing token: {message}"
        );
    }

    #[test]
    fn unseal_tokens_reports_a_single_attempted_token() {
        // ARRANGE
        let tokens = [token(1)];

        // ACT
        let message = unseal_tokens_with(&tokens, |_token: &Tpm2Token| -> Result<Passphrase> {
            Err(stale())
        })
        .expect_err("the only token should fail")
        .to_string();

        // ASSERT
        assert!(
            message.contains("1 tokens tried"),
            "message should name the token count: {message}"
        );
    }

    #[test]
    fn resolve_with_returns_esp_key_without_tpm() {
        // ARRANGE
        let expected = key(7);

        // ACT
        let resolved = resolve_with(None, false, || Some(key(7))).expect("the ESP key should win");

        // ASSERT
        assert_eq!(resolved.into_passphrase().as_slice(), expected.as_slice());
    }

    #[test]
    fn resolve_with_rejects_missing_esp_key() {
        // ARRANGE
        // ACT
        let result = resolve_with(None, false, || None);

        // ASSERT
        assert!(
            matches!(result, Err(LuksSealError::MissingEspKey)),
            "a missing ESP key should be reported"
        );
    }

    #[test]
    fn resolve_with_rejects_missing_state_when_tpm_is_available() {
        // ARRANGE
        // ACT
        let result = resolve_with(None, true, || Some(key(7)));

        // ASSERT
        assert!(
            matches!(result, Err(LuksSealError::MissingState)),
            "the TPM2 path needs the STATE device"
        );
    }

    #[test]
    fn resolve_with_reports_read_tokens_error() {
        // ARRANGE
        // ACT
        let result = resolve_with(Some("/nonexistent/muak-state"), true, || None);

        // ASSERT
        assert!(
            matches!(result, Err(LuksSealError::ReadTokens { .. })),
            "an unreadable STATE header should be reported"
        );
    }
}
