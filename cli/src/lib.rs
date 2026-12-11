//! Muak command-line library.

pub mod cli;
pub(crate) mod client;
pub mod commands;
pub(crate) mod format;

/// Returns the process exit status reported for a failed command.
#[must_use = "callers need the exit code to report the failure"]
pub fn exit_code(error: &anyhow::Error) -> i32 {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<commands::Failure>())
        .map_or(1, commands::Failure::code)
}
