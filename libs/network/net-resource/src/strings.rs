//! Static text table resolving `&'static str` condition fields.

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
    "Effect failed",
    "Panic",
    "Controller panicked",
];

/// Resolves a runtime string to a static text entry.
pub(crate) fn resolve(text: &str) -> Option<&'static str> {
    TEXTS.iter().copied().find(|candidate| *candidate == text)
}
