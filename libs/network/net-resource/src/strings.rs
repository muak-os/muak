//! Static text table resolving `&'static str` condition fields.

/// Reason reported while the dummy link is created.
pub const CREATING_LINK: &str = "CreatingLink";
/// Message reported while the dummy link is created.
pub const CREATING_LINK_MESSAGE: &str = "Creating dummy link";
/// Reason reported while the MTU is applied.
pub const SETTING_MTU: &str = "SettingMtu";
/// Message reported while the MTU is applied.
pub const SETTING_MTU_MESSAGE: &str = "Setting MTU";
/// Reason reported while the link is brought up.
pub const SETTING_UP: &str = "SettingUp";
/// Message reported while the link is brought up.
pub const SETTING_UP_MESSAGE: &str = "Setting link up";
/// Reason reported while the link is brought down.
pub const SETTING_DOWN: &str = "SettingDown";
/// Message reported while the link is brought down.
pub const SETTING_DOWN_MESSAGE: &str = "Setting link down";
/// Reason reported while the dummy link is deleted.
pub const DELETING: &str = "Deleting";
/// Message reported while the dummy link is deleted.
pub const DELETING_MESSAGE: &str = "Deleting dummy link";
/// Reason reported once the link matches its spec.
pub const CONVERGED: &str = "Converged";
/// Message reported once the link matches its spec.
pub const CONVERGED_MESSAGE: &str = "Link converged";
/// Message reported when an effect fails.
pub const EFFECT_FAILED_MESSAGE: &str = "Effect failed";
/// Reason reported when a store call fails.
pub const STORE_ERROR: &str = "StoreError";
/// Message reported when a store call fails.
pub const STORE_ERROR_MESSAGE: &str = "Store error";
/// Reason reported when a machine step fails.
pub const MACHINE_ERROR: &str = "MachineError";
/// Message reported when a machine step fails.
pub const MACHINE_ERROR_MESSAGE: &str = "Machine error";
/// Reason reported when a stored type does not match the expected type.
pub const TYPE_MISMATCH: &str = "TypeMismatch";
/// Message reported when a stored type does not match the expected type.
pub const TYPE_MISMATCH_MESSAGE: &str = "Type mismatch";
/// Reason reported when the executor hits an I/O failure.
pub const IO_ERROR: &str = "Io";
/// Message reported when the executor hits an I/O failure.
pub const IO_ERROR_MESSAGE: &str = "I/O error";
/// Reason reported when the executor rejects a name.
pub const INVALID_NAME: &str = "InvalidName";
/// Message reported when the executor rejects a name.
pub const INVALID_NAME_MESSAGE: &str = "Invalid name";
/// Reason reported when the executor rejects a link kind.
pub const UNSUPPORTED_KIND: &str = "UnsupportedKind";
/// Message reported when the executor rejects a link kind.
pub const UNSUPPORTED_KIND_MESSAGE: &str = "Unsupported kind";

/// Condition types, reasons, and messages used by the link resource.
pub static TEXTS: &[&str] = &[
    "Ready",
    "Progressing",
    "Degraded",
    "DummyPresent",
    "Dummy link present",
    "MtuMismatch",
    "MTU mismatch",
    "LinkDown",
    "Link is down",
    "LinkUp",
    "Link is up",
    "DeleteFailed",
    "Delete failed",
    "EffectFailed",
    EFFECT_FAILED_MESSAGE,
    "Panic",
    "Controller panicked",
    CREATING_LINK,
    CREATING_LINK_MESSAGE,
    SETTING_MTU,
    SETTING_MTU_MESSAGE,
    SETTING_UP,
    SETTING_UP_MESSAGE,
    SETTING_DOWN,
    SETTING_DOWN_MESSAGE,
    DELETING,
    DELETING_MESSAGE,
    CONVERGED,
    CONVERGED_MESSAGE,
    STORE_ERROR,
    STORE_ERROR_MESSAGE,
    MACHINE_ERROR,
    MACHINE_ERROR_MESSAGE,
    TYPE_MISMATCH,
    TYPE_MISMATCH_MESSAGE,
    IO_ERROR,
    IO_ERROR_MESSAGE,
    INVALID_NAME,
    INVALID_NAME_MESSAGE,
    UNSUPPORTED_KIND,
    UNSUPPORTED_KIND_MESSAGE,
];

/// Resolves a runtime string to a static text entry.
pub(crate) fn resolve(text: &str) -> Option<&'static str> {
    TEXTS.iter().copied().find(|candidate| *candidate == text)
}
