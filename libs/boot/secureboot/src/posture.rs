//! Secure Boot firmware posture.

use firmware::variable::{EFI_GLOBAL_VARIABLE, EFI_IMAGE_SECURITY_DATABASE, Id, Store};

use crate::siglist;

/// Secure Boot enabled flag variable.
pub const SECURE_BOOT: Id = Id::new("SecureBoot", EFI_GLOBAL_VARIABLE);

/// Setup Mode flag variable.
pub const SETUP_MODE: Id = Id::new("SetupMode", EFI_GLOBAL_VARIABLE);

/// Platform Key variable.
pub const PK: Id = Id::new("PK", EFI_GLOBAL_VARIABLE);

/// Key Exchange Key variable.
pub const KEK: Id = Id::new("KEK", EFI_GLOBAL_VARIABLE);

/// Signature database variable.
pub const DB: Id = Id::new("db", EFI_IMAGE_SECURITY_DATABASE);

/// Snapshot of Secure Boot firmware state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    /// Secure Boot enforcement is enabled.
    pub enabled: bool,
    /// Firmware is in Setup Mode, meaning no Platform Key is enrolled.
    pub setup_mode: bool,
    /// A Platform Key is present.
    pub pk_present: bool,
}

/// Secure Boot enforcement posture reported by firmware.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Firmware is enforcing Secure Boot.
    Enabled,
    /// Our keys are enrolled but enforcement is not active yet.
    Pending,
    /// Our keys are not enrolled, so Muak does not own Secure Boot.
    Disabled,
}

/// Disagreement between the configured intent and the firmware state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    /// Configuration enables Secure Boot but our Platform Key is not enrolled.
    NotEnrolled,
    /// Configuration disables Secure Boot but our Platform Key is still enrolled.
    KeysRemain,
    /// Configuration disables Secure Boot but firmware still enforces it.
    EnforcingWhileDisabled,
}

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

/// Derives the Secure Boot posture, treating only our Platform Key as enrolled.
#[must_use = "callers must branch on the Secure Boot posture"]
pub const fn status(state: &State, ours: bool) -> Status {
    if state.enabled {
        Status::Enabled
    } else if ours {
        Status::Pending
    } else {
        Status::Disabled
    }
}

/// Describes how config disagrees with our keys in firmware, if at all.
#[must_use = "callers must handle config disagreeing with the enrolled keys"]
pub const fn mismatch(config_enabled: bool, state: &State, ours: bool) -> Option<Mismatch> {
    match (config_enabled, state.enabled, ours) {
        (true, _, false) => Some(Mismatch::NotEnrolled),
        (false, true, _) => Some(Mismatch::EnforcingWhileDisabled),
        (false, false, true) => Some(Mismatch::KeysRemain),
        _ => None,
    }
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
