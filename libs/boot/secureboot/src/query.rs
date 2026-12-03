//! Readers for the Secure Boot state exposed by firmware.

use firmware::variable::{Id, Store};

use crate::variables::{PK, SECURE_BOOT, SETUP_MODE};
use crate::{State, siglist};

/// Reads Secure Boot state from `store`.
///
/// # Errors
///
/// Returns an error if a firmware variable cannot be read.
pub fn read<S: Store>(store: &S) -> Result<State, S::Error> {
    Ok(State {
        enabled: enabled(store)?,
        setup_mode: setup_mode(store)?,
        pk_present: pk_present(store)?,
    })
}

/// Returns whether Secure Boot is enabled.
///
/// # Errors
///
/// Returns an error if the Secure Boot variable cannot be read.
pub fn enabled<S: Store>(store: &S) -> Result<bool, S::Error> {
    Ok(first_byte(store, &SECURE_BOOT)? == Some(1))
}

/// Returns whether the system is in Setup Mode.
///
/// # Errors
///
/// Returns an error if the Setup Mode or Platform Key variable cannot be read.
pub fn setup_mode<S: Store>(store: &S) -> Result<bool, S::Error> {
    if let Some(first) = first_byte(store, &SETUP_MODE)? {
        return Ok(first == 1);
    }

    Ok(!present(store, &PK)?)
}

/// Returns whether a Platform Key is present.
///
/// # Errors
///
/// Returns an error if the Platform Key variable cannot be read.
pub fn pk_present<S: Store>(store: &S) -> Result<bool, S::Error> {
    present(store, &PK)
}

/// Returns whether the variable `id` is present with a non-empty payload.
///
/// # Errors
///
/// Returns an error if the variable cannot be read.
pub fn present<S: Store>(store: &S, id: &Id) -> Result<bool, S::Error> {
    Ok(first_byte(store, id)?.is_some())
}

/// Returns whether the enrolled Platform Key contains `certificate`.
///
/// # Errors
///
/// Returns an error if the Platform Key variable cannot be read.
pub fn platform_key_matches<S: Store>(store: &S, certificate: &[u8]) -> Result<bool, S::Error> {
    let mut matcher = siglist::Matcher::new(certificate);
    store.read(&PK, &mut |chunk| {
        matcher.feed(chunk);
        !matcher.matched()
    })?;

    Ok(matcher.matched())
}

// Reads the first payload byte, which is `None` for an absent or empty variable.
fn first_byte<S: Store>(store: &S, id: &Id) -> Result<Option<u8>, S::Error> {
    let mut first = None;
    store.read(id, &mut |chunk| {
        let Some(byte) = chunk.first() else {
            return true;
        };
        first = Some(*byte);
        false
    })?;

    Ok(first)
}
