//! Runtime settings for the network reconcile binaries.

/// Returns the current Unix epoch time in milliseconds.
#[must_use = "the timestamp must be recorded in a condition"]
pub(crate) fn now_ms() -> u64 {
    reconcile_core::clock::epoch_ms(std::time::SystemTime::now())
}
