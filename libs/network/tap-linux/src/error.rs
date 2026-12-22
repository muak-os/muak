//! Error type and shared result alias.

/// Errors reported by the TAP adapter, shared with the Linux network primitives.
#[expect(
    clippy::module_name_repetitions,
    reason = "The public error type name intentionally includes the crate name"
)]
pub type TapError = net_sys_linux::error::NetSysError;

/// Shared result type for TAP adapter operations.
pub type Result<T> = core::result::Result<T, TapError>;
